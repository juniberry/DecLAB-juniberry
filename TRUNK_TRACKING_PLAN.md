# Trunk tracking: implementation plan

Status: **mostly landed** (2026-11-25) — M0/M1/M2 (full UX), M3 (DMR), M4
(NXDN Type C), M5 (TETRA) and M2.5 (P25 phase 2 LCCH) are done; recording,
CSV and a CLI `--trunk` are in. `docs/DESIGN.md` has a short section.
The P25 Motorola talker alias (M6) landed 2026-11-26 (framing, cipher,
all three carriers); the DMR alias is still open. Remaining: OTA aliases
for DMR (pending a checked layout), and the NXDN Type C air-path
verification is blocked on a receiver sync bug (see the note under M4).

Decisions confirmed by the user:

- Dedicated trunk **workspace in its own native window** (changed from the
  original in-window page on request), not a replacement for the right-hand
  tabs.
- Protocol order: **P25 (phase 1 first, phase 2 control channel next)**, then
  **DMR Tier III**, then **NXDN**, then **TETRA**.
- Persistence: **per-system `key=value` files**, no new serialization
  dependency.
- Default follow mode: **selected only**. The radio is quiet until the user
  stars talkgroups or radios.
- TETRA: **focus the call/timeslot on the same carrier**; do not open a VFO
  on the same frequency.
- Rule precedence: **Never/lockout vetoes**, then Always accepts, then the
  system mode.
- Conventional voice: **share the same store, naming and tags** under a
  frequency/colour-code system key.
- Call history: **persist counters, first/last and record data only**; the
  call log is session-scoped in v1.
- Recording: **one WAV per followed call**, named by system/TG/time.
- Multiple systems: **supported at once**, with global defaults and
  per-system rule overrides.
- Hold: **stop all automatic following** until released.
- Signalling: **decoded message log plus unknown fields and raw bytes**.
- Records: **confidence/status flags** (unknown, suspected, confirmed), in
  addition to names, tags and notes.
- Imports: **documented generic CSV**.
- Recordings: **a separate trunk recordings folder**.
- Names: **two fields per record** — a user-defined `name` and an
  auto-filled over-the-air `alias`; both are kept and shown.
- Banner: **on discovery of a new system** — the first time a system key is
  seen in the store — not on every re-lock.

## Progress log

- **M0 (foundations + P25 read-only)** — done. API trunk types, `Sink::trunk`,
  `Command::Trunk`; engine queue + `Host::take_trunk`/`take_all_trunk`;
  `crates/declab-trunk` (model, store, key, persist); P25 status+grants; GUI
  trunk page; persistence with debounced save.
- **M1 (rules + selective follow)** — done. `rules::follow_priority`, per-record
  `follow`/`priority`/`lockout`, per-system `FollowRules` (default selected);
  editable trunk UI; `trunk_follow` replaced `follow_calls`; follower role
  restored across restart and released on decoder change.
- **M5 (TETRA)** — done. TETRA emits `TrunkStatus`
  (protocol, MCC/MNC/colour/LA) and same-carrier grants from D-SETUP; data
  populates. Same-carrier grants are followed by sending `FocusCall` to the
  control decoder (which marks the focused call in its heard list and mutes
  every other timeslot) instead of opening a VFO, and a followed/recorded call
  is written to a WAV on the control VFO.
- **M3 (DMR Tier III)** — done. Grants (LPCN/slot, group/private, source,
  emergency) and control-channel status (SysCode net/site + colour code)
  emit. `Chan_Freq` (C_BCAST announcement 5 plus its MBC continuation) is
  decoded into a per-channel LPCN→frequency map, which resolves grants
  automatically; a manual base+step plan remains as the fallback.
- **M2 (full UX)** — done. Inline name editing (with OTA-alias hint), a
  free-text search over talkgroups/radios (also tags and notes), a
  user-resizable name column (drag the ⇔ handle, width persisted per system
  as `ui.name_width`), sortable column headers (click to sort by id, name,
  priority, radios/TG, last), inline comma-separated tags and notes editing,
  a tabbed workspace (Talkgroups / Radios / History / Signalling), a session
  call log (History tab), a control-channel message log (Signalling tab),
  and per-system CSV import/export (RFC 4180).
- **Controller extraction** — done. `declab-trunk/src/controller.rs`:
  `choose_victim` (priority preemption) and `stale` (hang), used by the GUI,
  with tests.
- **Tests** — `declab-trunk` (21): store ingest, key, rules, persistence,
  controller, multi-protocol isolation, history dedup, CSV round-trip,
  band plan, signalling log, channel map. `declab-decoders` (44): P25 grant,
  TETRA status/grant/focus, DMR grant/Chan_Freq, NXDN CAC status/grant,
  voice-adapter merge.
  `declab-engine` (3): trunk queue end-to-end. `declab-gui` (46).
- **Lifecycle/UI** — no popup on new-system discovery (the `announced` flag
  is kept for the store but nothing is shown); `stop()` clears the follow
  controller's active grants; `on_exit` saves trunk records; the trunk
  workspace is a separate native window rendered as a **deferred viewport**
  (`show_viewport_deferred` over `Arc<Mutex<TrunkState>>`), repainting on its
  own ~250 ms cadence (plus on input) so it does not double the main window's
  60 fps render work. Talkgroup/radio ids turn green while their call is being
  heard (driven by the follower's lock, not the grant stream), a red ● marks a
  call actually being recorded, and a "live only" filter hides idle rows.
- **Recording** — per-call WAV recording for followed talkgroups/radios.
  A `record` flag per record (with a ⏺ toggle in the tables, persisted), and
  the follow controller opens a 16-bit WAV (`Host::write_vfo_audio`) named
  `<config>/recordings/<system>-<id>-<epoch-ms>.wav` and finishes it on call
  end, retune, or exit. TETRA same-carrier calls record the control VFO's
  audio, which `FocusCall` narrows to the focused call's timeslot.
- **CLI** — `declab run <decoder> --trunk` prints each trunk report (status,
  grants, aliases and control-channel signalling) as it arrives, for headless
  control-channel monitoring.

Remaining: M6 polish (DMR OTA aliases).

**M6 P25 Motorola talker alias** — done (2026-11-26). Ported from
GopherTrunk's clean-room work (Apache-2.0, issues #376/#773, attribution
in `crates/declab-pmr/src/p25/alias.rs`): the message framing (SUID =
WACN(20)+system(12)+radio(24), obfuscated UTF-16 BE alias, trailing
CRC-16/GSM over SUID+cipher, the cipher region self-delimiting so
block pad is stripped), the length-seeded per-byte cipher with its
256-byte table, and all three fragment carriers — phase 1 voice-channel
link control (LCF 0x15 header / 0x17 blocks, 44 bits each), phase 2
FACCH-S MAC PDUs (0x91 header / 0x95 data, nibble-aligned fragments,
fixed 64/100-bit widths), and the control channel's vendor TSBK 0x15
under MFID 0x90/0xA4 (now `Tsbk::VendorAlias`, never falling through
the standard path). Both P25 adapters emit `TrunkAlias` for the radio;
the store fills the record's OTA alias (test:
`an_alias_fills_the_radio_s_ota_name`). The decoders pin the real
capture ground truth: RID 200062 → "CRIO 0062", CRC 0x6A96
(`decodes_the_real_capture_message`, `assembles_the_facch_pdus`,
`the_lc_assembler_reassembles_44_bit_blocks`).

**M4 (NXDN Type C CAC)** — done (2026-11-25). The RCCH frame's CAC (LICH
fct 0, 300 bits after the LICH) decodes whole: 155 bits (SR + a 147-bit
message), CRC-16 (poly 0x1021, 17-bit register started 0xC3EE, appended
field; layouts after DSD-FME, which interoperates with real Type C
systems), the 12×25 interleave, two of fourteen punctured. `CacMsg` keeps
the message packed so fields are read and written by position. The NXDN
adapter converts: SRV_INFO's location id gives the system/site (global
10+10, regional 14+8, local 17+5 bits, RAN = site % 64); SITE_INFO's
channel access information is the band plan (RCN 1: direct frequency
assignment, base 100/330/400/750 MHz, step 1.25/3.125 kHz), which turns
VCALL_ASSGN/DCALL_ASSGN grants' OFN into Hz (calibrated where CCH_INFO
names the control channel's own OFN: the measured error, like P25's);
CCH_INFO and ADJ_SITE_INFO fill the Sites tab; the status goes out while
CACs still come and no conventional call is decoded. Channel-number
systems keep the raw number as their `lpcn`, which the trunk store's band
plan resolves, as DMR's LPCNs do. Tests: `cac_round_trip` (pmr, CRC and location ids),
`decodes_a_type_c_control_channel` (decoders, SRV_INFO + SITE_INFO +
VCALL_ASSGN through the receiver over the air); simulator `nxdn_trunk_make`
(CAC control channel plus a granted conventional call on the traffic
carrier). Not decoded: Type D/IDAS SCCH (its own OSM format) and NXDN96
full-rate voice. A real Type C capture exists —
`captures/NXDN_422.213MHz_10Msps.cs8`, a live 422.213 MHz Type C system —
but the CAC message layouts have not been checked against it yet (the CRC
scheme in particular comes from one open implementation). First task for
the next agent: decode it in the GUI (`cargo run --release -p declab-gui --
captures/NXDN_422.213MHz_10Msps.cs8 --rate 10000000 --freq 422.213M
--chan 422.213M --decoder voice`, the digital-voice mode detection takes
it from there) and confirm SRV_INFO/SITE_INFO/CCH_INFO/VCALL_ASSGN come
out with plausible values, CRCs passing, before trusting the air-path
layouts. The card's "CAC messages" and "CRC fails" counters tell whether
the channel coder agrees with the air. On that same system live (2026-11-25):
channel-number grants reach the trunk store as `lpcn`; the follow works
once the system's band plan (base + step) is entered in the workspace
header — following after the band-plan entry has **not** been confirmed on
the air yet.

**Phantom systems on foreign carriers** — fixed (2026-11-25, seen live: a
user on an NXDN control channel had a DMR Tier III system "locked" too).
The voice adapter ran every mode's decoder for detection and merged all of
their trunk reports; on a signal that is not theirs they read nonsense
whose CRC sometimes passes (NXDN bursts look like DMR sync now and then).
Trunk reports and the follow path now come only from the mode on the air,
a mode switch unlocks the system the old mode had reported, and a Tier III
status needs three CSBKs, so a stray one cannot mint a system. Test:
`a_nxdn_control_channel_reports_nxdn_only`.

## For the next agent

Everything up to here is done and tested in simulation; the open items, in
the order that pays:

1. **NXDN Type C air path: BLOCKED on a receiver sync bug.** The real
   capture `captures/NXDN_422.213MHz_10Msps.cs8` decodes 60 s of
   signal (in −23.6 dBFS) with the mode detector never leaving
   Searching: no LICH sync at 0 Hz offset nor ±15/30/50/75 kHz. An
   offline spectrum analysis of the file shows a strong FM carrier at
   exactly 0 Hz offset (in ±5 MHz of deviation energy — normal for a
   control channel with data bursts) with an 18 kHz component and a
   second, 2.213 MHz-away carrier with ~13 kHz deviation energy, so
   the signal is there and the receiver's LICH/correlator path is the
   suspect. Next step: run the NXDN receiver against the capture
   directly (bypassing the voice adapter's multi-mode scan, e.g. a
   temporary `nxdn`-only mode or a `declab-pmr` example like
   `tetra_file`) and debug `Receiver::process`'s sync acquisition on
   the real symbols. The CAC layouts themselves remain unverified
   against this file until sync works.
2. **DMR OTA aliases** (M6): check the talker-alias PDU layout against
   SDRTrunk/DSD-FME documentation and a capture
   (`captures/DMR_MOTO_CONNECT_451.524MHz_10Msps.cs8` exists) before
   implementing. The shared alias-report path (`TrunkAlias` → store)
   landed with the P25 alias work, so DMR only needs its own fragment
   decoder.
3. **Type D/IDAS (SCCH)** if a real system needs it: the OSM/ISM 24-bit
   message format (DSD-FME's `NXDN_decode_scch`, area/repeater/id layout,
   busy-repeater grants) is a separate decoder from the CAC.
4. NXDN/TETRA have no standard broadcast alias; nothing to do unless
   vendor documentation turns up.
5. Simulators for every change: extend `nxdn_trunk_make` / `sim::frame_cac`
   first, then the adapter, then the test. `cargo test --workspace` is
   green; keep it so.

Known limits (documented above, not bugs): NXDN96 full-rate voice, NXDN
data calls (DCALL bodies), the Type C "Short CAC" SCCH on an RCCH frame,
and the phase 2 IECI.

**M2.5 (P25 phase 2 LCCH)** — done (2026-11-25). The LCCH burst (DUID 13,
unscrambled; the scrambled DUID 4 is the IECI and stays undecoded, as OP25
leaves it) decodes with the same RS (63,35) path a SACCH uses, but 30
hexbits of data — 164 MAC bits plus a CRC-16 (OP25's `crc16`,
`p25p2::lcch_crc`, with the field generated by `lcch_field`). Its MAC
messages' abbreviated form (top bits 01) converts to phase 1 TSBKs (OP25
`convert_abbrev_msg`), so the phase 2 control channel's grants, IDEN
updates, NET_STATUS and RFSS_STATUS reuse the phase 1 TSBK handling: the
`p25p2` adapter keeps its own band map, emits `TrunkStatus` (with the
LCCH's colour code as the NAC) and `TrunkGrant`s, and a NET_STATUS seeds
the system's traffic channels' scrambling. The card's headline becomes
"P25 phase 2 control channel". Test: `reads_a_phase_2_control_channel`
(simulator: IDEN + NET_STATUS + RFSS_STATUS + grant LCCH bursts).

**Frequency-error correction** — done (2026-11-25, from a real capture
`captures/declab_411.975MHz_10Msps.cs8`, WACN BEE00 sys 1AC NAC 1A1: a
phase 1 CC on 410.2075, phase 2 traffic on 413.58/410.33/411.16): the
control channel's band/channel number (NET_STATUS/RFSS_STATUS) versus
where the decoder measures it gives the radio's tuning error (−5.6 kHz
here), and every grant's band-plan frequency is corrected by it
(`freq_correction` in the P25 and p25p2 adapters). Before this, a radio
with a few kHz of error opened followers that never locked — no audio.
Test: `grants_are_corrected_for_the_tuners_frequency_error`.

**P25 acquisition confirmation** — done (2026-11-25): an acquiring
frame's events are held until a second frame confirms at the declared
spacing (`held` in the P25 receiver). Investigation conclusion worth
keeping: the capture's 410.3319 MHz carrier, which logs repeating
"private call" TDULCs at rho = 1.00 with the system's real NAC at NID
distance 0, is a real idle/hangtime phase 1 carrier of a mixed-phase
system — NOT a phase 2 misread. A modulation-level rejection (the
H-DQPSK idea) was explored and correctly abandoned.

**OTA aliases (M6)** — the P25 Motorola alias landed (2026-11-26, see
the progress log); the remaining work, by protocol:

- **DMR** — implementable now in principle (Motorola talker alias as
  Data-Header/UDT blocks, UTF-8/UTF-16 reassembly); decode only after
  checking the layout against SDRTrunk/DSD-FME documentation and a capture.
  The emit/store path exists (`TrunkAlias`), only the DMR fragment decode
  is missing.
- **P25** — done 2026-11-26 (framing + cipher + the three carriers, see
  the progress log; reference notes in
  `docs/references/motorola-talker-alias.md`, with the TSBK 0x15 layout
  from GopherTrunk's `tsbk_vendor.go`).
- **NXDN** — no standard broadcast alias; revisit if documentation on any
  IDAS/NEXEDGE vendor extension turns up.
- **TETRA** — air interface carries numeric SSI/TSI only; names are not
  broadcast, so aliases will only ever come from a user record/CSV import.

Not built (the simplified M2 UX): the separate Live, Sites and Rules tabs
from section 4.3 — follow rules and the band plan are edited in the system
header instead, and there is no per-call Live view.

## 1. Goal

Turn the current "follow a grant" behaviour into a real trunk-tracking
workspace for DMR Tier III, NXDN, P25 (phase 1 and 2) and TETRA:

- recognise that a VFO is locked to a control channel and identify the
  **system** and **site**;
- show every talkgroup, radio (unit/subscriber), call and grant the control
  channel reveals, live and over time;
- let the user edit names, tags, colours, notes and confidence, per system,
  and keep that knowledge between runs;
- let the user decide **which** talkgroups and radios are followed, instead of
  following every grant;
- keep enough history and raw signalling to reverse-engineer an unfamiliar
  system;
- make the whole thing usable from the GUI when a control channel appears,
  without disturbing the band, waterfall and ordinary VFO workflow.

Non-goals for the first landing: transmitting, decoding encrypted voice,
bypassing encryption, or pretending an unknown protocol is understood. Data
calls may be listed and followed but voice is the priority.

## 2. What exists today

### 2.1 API

- `declab_api::Follow { hz, label, encrypted }` (`crates/declab-api/src/lib.rs:455`)
  is the whole grant vocabulary: no system, site, talkgroup number, radio
  number, timeslot, call kind, priority or emergency flag.
- `Sink::follow` is a per-block vector (`lib.rs:370`), drained by the worker.
- `Sink::heard` carries a whole `Heard` list (`lib.rs:390`, types at
  `lib.rs:162-220`) with `HeardGroup`, `HeardRadio` and `NearbyCell`. It is
  per-VFO, ephemeral, capped at 500 entries, cleared on reset and only sent
  while that decoder is active.
- `Panel`/`Command` are the only GUI-to-decoder path (`lib.rs:463-515`);
  `Sink::custom` is the decoder-to-panel path.

### 2.2 Engine

- One worker per VFO. `Sink::follow` is queued in `VfoShared::follow`
  (`crates/declab-engine/src/host.rs:288`) and read with
  `Host::take_follows` (`host.rs:506`).
- `Host::set_vfo_follower` marks a VFO whose sound waits its turn
  (`host.rs:498`); `SPEAKER_HOLD` is 1 s (`host.rs:265`).
- `DecoderView` (`host.rs:143`) holds lock, card, measurements, heard, data
  packets, locations and datagrams. There is no trunk status.
- `Host` knows each VFO's decoder id and frequency but not its system.

### 2.3 GUI

- Follow policy lives in `App::follow_calls` (`apps/declab-gui/src/main.rs:844`):
  every grant within 90 % of the span opens a VFO with the requesting
  decoder; the oldest follower is evicted when all 8 are used; a follower
  closes 4 s after grants and lock stop; the radio is never retuned.
- `vfo::Following` (`apps/declab-gui/src/vfo.rs:58`) keeps only label,
  encrypted, opened/wanted/busy timestamps.
- `Heard` is drawn as two sortable tables by `panels::heard`
  (`apps/declab-gui/src/panels.rs:601`) inside Digital voice's Heard tab
  (`apps/declab-gui/src/data_tabs.rs`). There is no editing, filtering,
  tagging or persistence.
- Prefs are flat `key=value` lines in `prefs.txt`
  (`apps/declab-gui/src/prefs.rs`), read once and written whole. Good for
  settings, not for per-system records.
- Voice modes share one adapter (`crates/declab-decoders/src/voice.rs`)
  which merges each mode's `Sink` and forwards `follow` and the active mode's
  `heard`.

### 2.4 Decoders

| Mode | Control channel today | Grant data available | Gaps for this plan |
|---|---|---|---|
| P25 P1/P2 | TSBKs parsed: grants, grant update, IDEN_UPDATE, RFSS status, NET_STATUS_BCAST, adjacent site (`crates/declab-pmr/src/p25/mod.rs:296`). `Follow` is emitted from iden-band mapping in `declab-decoders/src/p25.rs:242`. | band + channel, talkgroup, source, encryption options, NAC, WACN/system/RFSS/site. | No unit/group affiliation, registration, emergency, service-option decode, talker alias; system identity is a log string only. |
| DMR Tier III | CSBK grants parsed with kind, LPCN, slot, emergency, target/source (`declab-pmr/src/dmr/pdu.rs:351`); C_ALOHA/C_BCAST/C_CLEAR and short LC too. | SysCode (model, network, site), LPCN, slot, source, target, emergency, encryption bit in the grant kind? | Adapter only logs CSBKs and never emits `Follow`. No LPCN to Hz band plan (`Chan_Freq` announcement is not decoded). No grant-update/CSBK variants beyond table B.1. |
| NXDN48/96 | RCCH frames' CAC decoded: SRV_INFO, SITE_INFO, CCH_INFO, ADJ_SITE_INFO and VCALL_ASSGN/DCALL_ASSGN into grants. Status and grants emit (`declab-decoders/src/nxdn.rs`). | location id (system/site), DFA band plan, group/private grants, emergency. | Type D/IDAS SCCH; NXDN96 full-rate voice. |
| TETRA | MAC/CMCE parses D-SETUP, D-CONNECT, D-TX GRANTED, releases, status, SDS, D-NWRK-BROADCAST (`declab-pmr/src/tetra/mac.rs:678`). | call id, calling party, group/private service, priority, grant number (timeslot/usage), encryption, neighbour cells (MCC/MNC/colour code/LA/main carrier). | No `Follow` at all. TETRA traffic is normally another timeslot on the **same carrier**, so the VFO-per-frequency follow model does not fit it. |

### 2.5 Tests and simulators

- `p25_trunk_make` (240 kS/s control channel plus a phase 2 call 90 kHz away)
  exercises the current follow path.
- `dmr_sweep`, `nxdn_sweep`, `tetra_make`, `p25_make` generate conventional
  and, for DMR, some Tier III CSBKs. There is no NXDN CAC simulator.
- `apps/declab-gui/src/sim.rs` drives the GUI headlessly.

## 3. Design principles

These are the decisions this plan is built on. The user's answers are in
section 15; this section explains the architecture that follows from them.

1. **A trunk store, not a bigger `Heard`.** Add a protocol-agnostic,
   persistent store of systems, talkgroups, radios, sites, calls and rules.
   `Heard` remains the simple summary for conventional use and for the card.
2. **Typed events in the API.** Decoders emit a small set of typed trunk
   reports. Do not overload `Follow`. The audit found that only P25 phase 1
   emits `Follow` today; DMR Tier III, NXDN, P25 phase 2 control and TETRA
   never do. A new report path is therefore not a migration of four working
   paths, it is the first working path for three of them.
3. **A store crate, no egui.** `crates/declab-trunk` owns data model,
   aggregation, rule evaluation, follow decisions, persistence and CSV. The
   GUI renders it and executes its decisions. This keeps the logic testable
   and leaves room for a CLI later.
4. **One store instance in the GUI**, aggregating reports from every VFO.
   A control channel VFO and its followers all contribute to the same system
   record.
5. **Per-system files under the config directory**, using the existing
   `key=value` idiom rather than adding serde/JSON as a new dependency.
6. **A dedicated Trunk workspace page**, surfaced when a control channel is
   first locked, plus a persistent "Trunk" entry in the top bar/rail. Do not
   silently replace the user's current view. The GUI's data tabs and decoder
   panels are currently shared per decoder type, not per VFO; the trunk page
   therefore gets its own App-level state and must not rely on a per-VFO
   `Panel`.
7. **Follow rules live in the store crate**: off / all / selected, per-TG and
   per-radio overrides, priority, lockout, encryption and emergency policy,
   priority preemption, hang time. The default is `selected`. The engine still
   opens and closes VFOs.
8. **TETRA is call-focus, not frequency-follow.** A TETRA grant selects a
   timeslot/call on the current carrier. The controller tells the decoder
   which call matters; it does not open another VFO unless the network grants
   a different carrier.
9. **Key derivation lives in `declab-trunk`, not in the decoders.** Decoders
   emit the raw identity fields; the store crate derives the stable `SystemKey`
   and handles migration. This keeps the fallback/merge logic in one place
   instead of duplicated across P25, DMR, NXDN and TETRA adapters.
10. **Adding `Command::Trunk` breaks one exhaustive match.** `dab.rs`'s
    `command` (`crates/declab-decoders/src/dab.rs:479`) matches `Command`
    exhaustively; it must gain a no-op arm when the variant is added. No other
    exhaustive `Command` match exists (the rest use `if let`/`_`).
11. **New crate wiring.** `crates/declab-trunk` is picked up by the workspace
    glob automatically, but it must be added to `apps/declab-gui/Cargo.toml`
    as a path dependency (and any future CLI use). It depends only on
    `declab-api` and `thiserror`, so it compiles without egui and without the
    `ui` feature.
12. **Timestamps have no chrono.** Persistence stores seconds since the Unix
    epoch as a number (`talkgroup.4001.last_seen=…`), and the UI formats it
    itself; do not introduce a date/time dependency just for record files.

## 4. Target UX

### 4.1 Entry points

- When a control channel reveals a system the store has never seen before, a
  compact banner appears under the top bar:
  `Control channel · P25 system 0xABC12 RFSS 1 site 3 · 853.4125 MHz [Open trunk]`.
  It is dismissible and marks the system as announced; re-locking a known
  system does not show it again.
- The top bar gains a `Trunk` button with a live badge (`2 systems`, `3 calls`).
- The VFO rail row for a control channel gets a `CC` badge; a follower row
  shows `↪ TG 4001`.
- `View -> Trunk` and a keyboard shortcut open the same workspace.

### 4.2 Workspace layout

A full central page (band/waterfall hidden while it is open, one click back):

```
┌ systems ─────────┬ header: system identity, site, CC, lock, quality, uptime ─────┐
│ ● P25 0xABC12    │ [Live] [Talkgroups] [Radios] [Sites] [History] [Signalling]   │
│   site 3  853.4  │ [Rules]                                                     │
│ ○ DMR net 12     │                                                             │
│                  │  search / filter chips / sort / bulk edit                   │
│                  │                                                             │
│                  │  main table or live view                                    │
│                  │                                                             │
└──────────────────┴─ active followers: TG 4001, TG 4010 (2/8) ───────────────────┘
```

The systems pane appears only when more than one system is known. The header
answers "what am I listening to" at a glance: protocol, system, site, colour
code/NAC, control frequency, lock state, decode quality, first seen.

### 4.3 Tabs

1. **Live**
   - control channel summary, current grants, active calls, talker changes;
   - per-call row: time, TG/unit, source, kind, channel, slot, encrypted,
     emergency, followed/ignored and why;
   - buttons: `Follow this call`, `Hold` (stops all automatic following until
     released, across every system), `Solo TG`, `Tune control`.
   - a rolling activity feed with the last N grants and calls.
2. **Talkgroups**
   - columns: follow star, TG number, name, confidence, tag/colour, calls, air
     time, distinct radios, first seen, last heard, live, encrypted, priority,
     lockout, notes;
   - inline name editing (double-click or Enter), context menu with rename,
     set tag, follow always/never, lockout, priority, copy ID, export;
   - filters: all / followed / new / live / encrypted / emergency / locked
     out / unnamed / has notes / confidence; free-text search over number,
     name, tags, notes;
   - multi-select for bulk follow/tag/lockout.
3. **Radios**
   - same editing model for unit IDs: name, tag, role, follow/never, priority,
     calls, talk time, groups heard on, first/last seen, position if known,
     encrypted, notes;
   - "radios seen on this TG" drill-down.
4. **Sites**
   - current site and neighbours from the control channel: RFSS/site,
     control and voice channels, colour code/NAC/LA, signal quality, click to
     tune or add a control-channel VFO;
   - band plan: discovered IDEN/Chan_Freq entries, plus manual base/step/offset
     entries for systems that need them.
5. **History**
   - calls in this session and, optionally, persisted recent calls:
     start, duration, system/site, TG/name, source/name, frequency, slot,
     encrypted, emergency, followed, recorded;
   - filters and export.
6. **Signalling**
   - a filterable, timestamped control-channel log with decoded fields and raw
     bytes for unknown opcodes/PDUs; the existing Hex data tab stays for
     payload data;
   - filters by message type, TG, unit, CRC, unknown;
   - "watch for a talker alias" and "mark unknown as ..." helpers;
   - each record can be marked unknown, suspected or confirmed, and a name
     can be marked as user-set or observed; this flag is shown as a badge and
     is filterable.
7. **Rules**
   - global defaults and per-system override: follow mode (off/all/selected),
     follow private calls, follow encrypted, emergency always, group-call
     only, max followers, hang time, preemption, "only open followers when
     the frequency is inside the span";
   - per-system import/export.

### 4.4 Editing and persistence behaviour

- Name/tag/note edits save when focus leaves the field, plus a debounced
  background save (1-2 s) and a save on exit.
- A record created from the air starts as `unnamed` and `new`; the UI shows
  "seen" counts and first/last times so the user can decide what to name.
- Each talkgroup and radio has **two name fields**: `name` (user-defined) and
  `alias` (over-the-air, auto-filled). The OTA alias is written by
  `TrunkAlias` events and never overwritten by the user; the user name is
  edited in the table. The UI shows the user name if set, otherwise the OTA
  alias, otherwise the canonical ID (`TG 4001`, `Radio 1234567`). A tooltip
  or the detail panel shows both fields when both exist, and there is a
  "copy OTA alias to name" action rather than a destructive override.
- DMR talker alias is the first OTA alias to implement (see section 15);
  P25 is gated on a real capture, and TETRA/NXDN have no standard alias.
- Import/export is a documented generic CSV, so spreadsheets work. A round
  trip preserves names, tags, notes, confidence and rules. Column order and
  escaping are documented in the file's module docs and the user docs.

## 5. Architecture

### 5.1 New crate: `crates/declab-trunk`

Pure library, no egui, depends on `declab-api` and `thiserror`.

```
SystemKey      stable protocol + identity string, filename-safe
TrunkProtocol  P25 | DmrTier3 | Nxdn | Tetra | Unknown
SystemRecord   protocol, display name, identity fields, first/last seen,
               sites, talkgroups, radios, rules, stats
SiteRecord     system, RFSS/site/colour/LA/NAC, control/voice channels,
               band plan, neighbours, first/last seen
TalkgroupRecord id, name (user), alias (over the air), tags, notes, confidence,
               follow, priority, lockout, calls, air_s, first_s, last_s,
               radios seen
RadioRecord    id, name (user), alias (over the air), tags, notes, confidence,
               follow, priority, lockout, calls, talk_s, groups seen,
               position, first/last
CallRecord     id, system/site, kind, TG/unit, source, channel, slot,
               encryption, emergency, start, end, followed, recorded
FollowRules    mode, private, encrypted, emergency, max, hang, preemption
TrunkStore     maps, rule evaluation, report ingestion, migration,
               load/save, CSV import/export
```

Suggested files:

- `src/lib.rs`: public types, re-exports, module docs.
- `src/model.rs`: records and IDs.
- `src/store.rs`: ingestion, aggregation, pruning, migration.
- `src/rules.rs`: follow policy and preemption.
- `src/persist.rs`: per-system `key=value` files, escaping, atomic write.
- `src/csv.rs`: import/export.
- `src/tests/`: rule, migration, persistence round-trip, CSV and simulated
  multi-system tests.

### 5.2 API additions (`crates/declab-api`)

Replace the minimal `Follow` path with first-class reports. Keep `Follow`
only as a compatibility shim while the old path is migrated, then remove it.

```rust
pub enum TrunkProtocol { P25, DmrTier3, Nxdn, Tetra, Unknown }

pub struct TrunkIdentity {
    pub protocol: TrunkProtocol,
    /// Filled by `declab-trunk` from the fields below; decoders leave it empty.
    pub key: String,
    pub system_name: String,
    pub site_name: String,
    pub wacn: Option<u32>,
    pub system_id: Option<u16>,
    pub rfss: Option<u8>,
    pub site: Option<u8>,
    pub nac: Option<u16>,
    pub color_code: Option<u8>,
    pub mcc: Option<u16>,
    pub mnc: Option<u16>,
    pub location_area: Option<u16>,
}

pub struct TrunkStatus {
    pub identity: TrunkIdentity,
    pub locked: bool,
    pub control_hz: f64,
    pub since_s: f64,
    /// Signal quality as the mode measures it, 0..=1 if available.
    pub quality: Option<f32>,
    pub control_frames: u64,
}

pub enum GrantKind {
    GroupVoice, PrivateVoice, GroupData, PrivateData,
    Emergency, Telephone, Broadcast, Other,
}

pub struct TrunkChannel {
    /// Absolute downlink frequency when the decoder can compute it.
    pub hz: Option<f64>,
    /// Raw channel identifier ("band 1 ch 0x123", "LPCN 77 slot 1").
    pub raw: String,
    pub slot: Option<u8>,
    /// The grant is on the control channel's own carrier (TETRA).
    pub same_carrier: bool,
}

pub struct TrunkGrant {
    pub identity: TrunkIdentity,
    pub kind: GrantKind,
    pub group: Option<u32>,
    pub source: Option<u32>,
    pub target: Option<u32>,
    pub channel: TrunkChannel,
    pub encrypted: bool,
    pub emergency: bool,
    pub priority: Option<u8>,
    /// A call id when the protocol has one (TETRA, P25).
    pub call: Option<u32>,
    pub at_s: f64,
}

pub enum CallEventKind { Start, Talker, End }

pub struct TrunkCallEvent {
    pub identity: TrunkIdentity,
    pub kind: CallEventKind,
    pub call: Option<u32>,
    pub group: Option<u32>,
    pub unit: Option<u32>,
    pub slot: Option<u8>,
    pub encrypted: bool,
    pub at_s: f64,
    pub speech_s: f64,
}

pub struct TrunkAlias {
    pub identity: TrunkIdentity,
    pub is_group: bool,
    pub id: u32,
    pub name: String,
    pub at_s: f64,
}

pub struct TrunkReport {
    pub status: Option<TrunkStatus>,
    pub grants: Vec<TrunkGrant>,
    pub calls: Vec<TrunkCallEvent>,
    pub aliases: Vec<TrunkAlias>,
    pub sites: Vec<SiteUpdate>,
}
```

`Sink` gains `pub trunk: TrunkReport` and `clear` empties its vectors and
status. The vectors keep capacity, as the rest of `Sink` does.

Why a report struct rather than more flat fields: it gives the engine one
queue to route, one type to test, and makes it obvious that a decoder report
is a batch. `status` is `Option` because it is sent only when it changes.

`Command` gains one variant for TETRA call focus and follower context:

```rust
Command::Trunk(TrunkCommand)
pub enum TrunkCommand {
    /// A follower was opened for this system and call: tag its events.
    Context { identity: TrunkIdentity, group: Option<u32>, unit: Option<u32> },
    /// Prefer this call's audio/interests on the current carrier (TETRA).
    FocusCall(Option<u32>),
    /// Do not decode/report this talkgroup on this VFO.
    IgnoreTalkgroup(u32),
}
```

The `voice` adapter forwards `Command::Trunk` to every mode (or to the active
one) and merges each mode's `sink.trunk` into its own report.

### 5.3 Engine additions

- `VfoShared::trunk: Mutex<Vec<TrunkReport>>` (a queue, so a slow GUI frame
  never loses events), with a cap and drop counting like `follow`.
- `worker_thread` drains `sink.trunk` into it after each `process`.
- `Host::take_trunk(id) -> Vec<TrunkReport>` and `Host::take_all_trunk()`
  returning `(VfoId, TrunkReport)`.
- `Host::set_vfo_context(id, Command::Trunk(Context { .. }))` simply uses
  `vfo_command`; no new engine state is needed.
- Keep `Host::take_follows` until the old path is removed.
- Optionally add `Host::vfo_channel_hz(id)` so the controller can associate a
  follower with its frequency without GUI state. Today the frequency lives in
  the GUI's `Slot`; the engine has the channel target but does not expose it.
- `Host::set_vfo_context` is not a new engine concept: use `vfo_command` with
  `Command::Trunk(TrunkCommand::Context { .. })` immediately after `add_vfo`.
  The `voice` adapter must route that command to its modes; today it only
  understands `Set` and the P25 phase 2 seed key.

The follow decisions are made in the GUI's store/controller, not in the
engine, because:
- the store needs the GUI's knowledge of all slots, user VFOs and prefs;
- a headless engine has no persistence or user rules today;
- the engine's job remains "run this decoder at this frequency".

If a CLI trunk mode is wanted later, the same `declab-trunk` controller can be
driven by a small host loop.

### 5.4 GUI additions

New files:

- `apps/declab-gui/src/trunk.rs`: app-side state, ingestion of reports,
  executing follow actions, save scheduling.
- `apps/declab-gui/src/trunk_ui.rs`: the workspace and tabs (split further if
  large: `trunk_live.rs`, `trunk_tables.rs`, `trunk_rules.rs`).

App fields:

```rust
trunk: declab_trunk::TrunkStore,
trunk_ui: trunk_ui::TrunkUi,
trunk_dirty: bool,
trunk_save_due: Option<Instant>,
trunk_seen: HashMap<SystemKey, Instant>,
```

Per frame, before drawing:
1. `for id in host.vfo_ids() { for r in host.take_trunk(id) { self.trunk.apply(id, r); } }`
2. `self.trunk.tick(now, vfo_state)` produces `Vec<TrunkAction>`.
3. Execute actions against the existing slot machinery (`push_slot`,
   `remove_slot`, `set_vfo_follower`, `vfo_command`).
4. Mark dirty if records changed; debounce-save.

`App::follow_calls` and `FOLLOW_HANG` are replaced by the controller. The old
`Following` struct gains `system: SystemKey`, `group: Option<u32>`,
`unit: Option<u32>` and `priority: u8`; the rail keeps its current look.

Two existing bugs must be fixed while touching this code: `App::start` re-adds
every slot but does not restore `set_vfo_follower`, and
`App::choose_decoder` replaces a slot's decoder without clearing its follower
flag. A follower that survives either path can otherwise play outside the
speaker arbitration or keep a stale system association.

`data_tabs::DataTabs` and `ism_tabs::IsmTabs` are single App-wide instances,
not per-VFO. The trunk page can follow that pattern for tab selection, but all
record data lives in the store, keyed by system, so switching VFOs never loses
it.

Only the selected VFO's `Sink::custom` reaches a panel; other VFOs' custom
messages are dropped. Trunk reports must therefore use the new engine queue
(`Host::take_trunk`), not `Sink::custom`. Non-selected VFO views are also
sampled every 15 frames, so the store is fed from the drain-every-frame queue
and never from the sampled view.

`vfo::rail` gets a callback/action for "open trunk for this VFO"; the
`Act` enum gains `OpenTrunk(usize)`.

The existing `panels::heard` stays for conventional voice and as a compact
summary; the Digital voice right-hand box gets an extra tab or a button that
opens the Trunk workspace when the store has a system. Once the new workspace
is stable, the Heard tab can be retired for control-channel VFOs.

### 5.5 Data flow

```
control-channel decoder
  -> Sink::trunk (status, grants, aliases, calls)
  -> voice adapter merges modes
  -> engine worker queues per VFO
  -> GUI drains all VFOs into TrunkStore
  -> store updates system/TG/radio/site/call records
  -> rules decide follow/ignore/preempt
  -> GUI opens/closes follower VFOs, tags them with TrunkCommand::Context
traffic-channel decoder
  -> Sink::trunk (call start/talker/end, aliases, speech seconds)
  -> same store, attributed by context or identity
```

## 6. System identity

A system record must be stable across retunes and restarts. Key generation
lives in `declab-trunk`, not in the decoders: a decoder fills `TrunkIdentity`
fields and the store derives the key. It is per protocol, preferring the most
stable fields known:

| Protocol | System key | Site fields | Fallback (identity incomplete) |
|---|---|---|---|
| P25 | `p25-<wacn:05X>-<sys:04X>` | RFSS, site, NAC, control Hz | `p25-nac-<nac:03X>-<khz>` or `p25-cc-<khz>` |
| DMR Tier III | `dmr-<net>-<site>` from SysCode; network is the system | site, colour code, LPCN plan | `dmr-cc-<khz>-<cc>` |
| NXDN | `nxdn-<system>` once CAC is decoded (as `key.rs` derives it) | site, RAN | `nxdn-cc-<khz>` |
| TETRA | `tetra-<mcc>-<mnc>` | colour code, LA, main carrier | `tetra-cc-<khz>-<cc>` |

Migration rules:

- A system first seen without its network identity is keyed by control
  frequency (and colour/NAC). When a status message reveals the real identity,
  the store merges the temporary record into the stable one and records an
  alias so a later re-discovery finds the same file.
- Merging keeps the oldest `first_seen`, sums counters, unions tags and
  talkgroups/radios, and keeps user names/notes when the target lacks them.
- The system key is never based on the user-visible name, so renaming does not
  fork a system.
- Filenames are `<sanitized-key>.kv`; a collision gets a numeric suffix and a
  warning, never silent overwriting.

Site vs system: P25 and DMR put many sites under one system. The store keeps
per-site records and a per-system aggregate; follow rules are per system by
default, with optional per-site overrides later.

State hygiene in the decoders is part of this work. The audit found:
- P25's `bands` map survives `reset()` (`crates/declab-decoders/src/p25.rs`),
  so a retune can resolve a grant with a band plan from the previous channel;
- DMR's `Kind`/system classification is not cleared when a control channel is
  lost (`declab-decoders/src/dmr.rs`);
- TETRA's receiver keeps `sync` across retunes until the next decode
  (`declab-decoders/src/tetra.rs`).

Each mode must clear its system/site/band accumulation on `reset()` or key it
by the site identity, and the control-lock status must expire (for example,
P25 already treats "last DUID was control" as a 2 s window at
`p25.rs:388-396`). The store must also handle a system that changes site on
the same VFO without inventing a new system.

## 7. Persistence format

Directory: `%APPDATA%\DecLAB\trunk\` on Windows, `~/.config/declab/trunk/`
elsewhere. Add a `DECLAB_CONFIG_DIR` override in `prefs::file()` and the new
module so tests and portable builds use a temporary directory.

One file per system, UTF-8, `key=value`, with a small header. Example:

```
# DecLAB trunk store v1
system.protocol=p25
system.key=p25-A1B2C-0123
system.name=County P25
system.wacn=0xA1B2C
system.system_id=0x0123
system.first_seen=2026-11-25T18:04:12Z
system.last_seen=2026-11-25T19:22:44Z
talkgroup.4001.name=Fire Dispatch
talkgroup.4001.alias=Fire Disp OTA
talkgroup.4001.tags=fire,dispatch
talkgroup.4001.follow=always
talkgroup.4001.priority=7
talkgroup.4001.lockout=0
talkgroup.4001.notes=Main county fire%2C north site
talkgroup.4001.calls=142
talkgroup.4001.air_s=934.2
talkgroup.4001.first_seen=...
talkgroup.4001.last_seen=...
radio.1234567.name=Engine 12
radio.1234567.alias=E12
radio.1234567.tags=fire
radio.1234567.follow=inherit
radio.1234567.calls=44
rule.follow_mode=selected
rule.follow_private=0
rule.follow_encrypted=0
rule.emergency_always=1
rule.max_followers=4
rule.hang_s=4.0
site.1.3.control_hz=853412500
site.1.3.nac=0x2A1
site.1.3.band.0=base=851000000 step=12500 offset=-45000000
```

Details:

- Keys are `section.id.field`. IDs are decimal unless the protocol prints hex
  in the UI; the store always uses one canonical form.
- Values escape `%`, `=`, newline and control characters as `%XX`. Notes are
  single-line.
- Writes are atomic: write `<file>.tmp`, `sync_all`, rename over the target.
- Load ignores unknown keys and bad lines (forward compatibility), but logs a
  warning for a malformed known key.
- A `schema=1` header allows a later migration.
- The store saves only files whose contents changed. A name edit triggers a
  save within 2 s; an exit save is best effort.
- Call history is not persisted by default in v1. Aggregate counters,
  first/last times and per-record names/tags/notes are. If the user wants a
  persistent call log, it goes in a separate capped file
  (`calls-<key>.kv`) so the main record file stays small.
- Import/export CSV columns:
  `type,id,name,alias,tags,notes,confidence,follow,priority,lockout` for
  records, plus a system header line. Named `.csv`, quoted per RFC 4180.

## 8. Follow rules

### 8.1 Data model

Per system:

```rust
pub enum FollowMode { Off, All, Selected }

pub struct FollowRules {
    pub mode: FollowMode,       // default Selected
    pub follow_private: bool,
    pub follow_encrypted: bool,
    pub emergency_always: bool,
    pub max_followers: usize,   // 1..=8, default 4
    pub hang_s: f32,            // default 4.0
    pub preempt: bool,          // replace a lower-priority follower
    pub follow_data: bool,
    pub min_priority: u8,       // selected mode threshold, default 0
}
```

Per talkgroup/radio:

```rust
pub enum FollowChoice { Inherit, Always, Never }
pub struct RecordPolicy {
    pub follow: FollowChoice,
    pub priority: u8,   // 0..=9, higher wins
    pub lockout: bool,
    pub record: bool,   // one WAV per followed call
}

/// How sure the user is that the name/role is right.
pub enum Confidence { Unknown, Suspected, Confirmed }
```

### 8.2 Decision

For each grant:

1. Normalise the grant to a `CallKey` (system, call id or group/unit, start
   time) and de-duplicate repeats within a short window. A repeated grant
   refreshes `last_grant` but does not open a second VFO.
2. Resolve the TG policy and the source-radio policy. Precedence:
   `lockout` on either side vetoes; `Never` on either side vetoes;
   `Always` on either side accepts; otherwise fall back to the system mode.
   Document this precedence in the UI tooltip.
3. Reject data/telephone/duplex kinds unless `follow_data`.
4. Reject encrypted unless `follow_encrypted`, unless `emergency` and
   `emergency_always`.
5. `Off` rejects everything; `All` accepts after the above; `Selected` accepts
   only `Always` or priority >= `min_priority`.
6. If a VFO already follows this frequency, refresh it and update its label.
7. If the frequency is outside the radio span, record `missed` with the
   reason; do not open a VFO.
8. If the max is reached:
   - with `preempt`, close the lowest-priority `follower` (never a user VFO,
     never an emergency call) if the new grant has higher priority;
   - otherwise record `queued/missed`.
9. If `same_carrier` (TETRA), do not open a VFO: send `FocusCall` to the
   control-channel decoder and record the call as followed.
10. Mark the follower's VFO with `TrunkCommand::Context` so its call events
    are attributed to the system/TG.

### 8.3 Recording

- When a follower is accepted and its record (TG or radio) has `record`, the
  controller opens a 16-bit WAV on that follower's VFO with
  `Host::write_vfo_audio` (`host.rs:559`). The existing API is already
  per-VFO, so no engine change is needed.
- Filename: `<recordings dir>/<system-safe>-<TG or unit>-<YYYYMMDD-HHMMSS>.wav`.
  On a name collision append `-2`, `-3`; never overwrite. The directory is a
  pref (`trunk_record_dir`) and defaults to a separate `trunk recordings`
  folder, not the auto-record directory.
- Close the file when the call ends (explicit end or hang), on retune, on
  follower removal, and on app exit. A write error is reported once per call
  in the activity feed and stops recording, not following.
- The controller keeps a small map from follower VFO id to open recording, so
  a VFO reused for another call cannot append to the previous file.
- TETRA same-carrier calls share one audio stream, so per-call recording there
  needs the decoder to surface only the focused call's audio. Ship VFO-based
  recording first; add TETRA recording with `FocusCall` in M5.
- Data/telephone calls are never recorded as voice.

### 8.4 End of a call

- A follower closes `hang_s` after both the last grant refresh and the last
  locked/call activity stop. The current code uses 4 s for both.
- Emergency calls get a longer hang (configurable) and are never preempted.
- If the decoder reports an explicit `CallEnd`, start the hang at that time.
- A user-held call/talkgroup is exempt from automatic closing.
- The hang timer and recording close timer are separate: a call may close its
  WAV at `CallEnd` while its VFO remains for `hang_s` of tail audio.

### 8.5 Interaction with the old policy

- The current `follow_calls` checkbox becomes the global `follow_mode`
  (off/all), with `selected` added.
- Old `follow_calls=1` prefs migrate to `mode=all`; `0` to `mode=off`.
- The old follower label logic remains for the rail, but labels come from the
  store names when known: `Fire Dispatch (TG 4001)` rather than `TG 4001`.

## 9. Protocol work

Order is chosen by value and completeness, not by effort.

### 9.1 P25 phase 1 and 2 (first)

- Add a `P25Identity` accumulator in `declab-decoders/src/p25.rs`: WACN,
  system, RFSS, site, NAC, current control channel, from NET_STATUS_BCAST and
  RFSS_STATUS_BCST. `SITE_STATUS_BCST` is not parsed today and should be added
  if the field is used; adjacency is parsed as a TSBK but discarded, so it
  needs to reach the store.
- Emit `TrunkStatus` whenever any identity field or control lock changes.
- Convert every grant TSBK to `TrunkGrant`: group/private, source, target,
  band+channel, slot, encrypted from service options, emergency, priority.
- Parse and emit:
  - GRP_AFFIL_RESP / GRP_AFFIL_QUERY (radio ↔ group affiliation),
  - UNIT_REG_RESPONS / UNIT_REG_COMMAND / DE_REGIST_ACK,
  - ADJ_STS_BCST_UNC and ADJ SITE STATUS (sites/neighbours),
  - SYS_SVC_BCAST (services, data/voice),
  - emergency bits in grants, call alerts, status/message updates,
  - talker alias if the system carries one (P25 alias is vendor-specific;
    implement only after confirming the format from a capture).
- Phase 2: the current `p25p2` receiver is traffic-only; LCCH control frames
  are not parsed at all (`crates/declab-decoders/src/p25p2.rs`, and the
  phase 2 module has no TSBK/LCP parser). A TDMA control channel needs a
  separate LCCH parser before it can emit status or grants. P25 phase 1's
  control channel remains the normal case and is the M0 target. Phase 2
  LCCH is a follow-up milestone, not an M0 item.
- Populate `SiteRecord` with IDEN band entries so a channel number resolves
  to Hz; keep unresolved grants visible with their raw channel. The band map
  is already decoded and persisted per VFO, but it is not cleared on retune.
- Tests: extend `p25_trunk_make` and add a multi-TSBK simulator covering
  IDEN + grants + affiliation + neighbours.

### 9.2 DMR Tier III

- Add `Csbk::Grant` → `TrunkGrant` conversion in
  `declab-decoders/src/dmr.rs`.
- Decode C_BCAST `Chan_Freq` (announcement 5) into a band plan, and add a
  manual band-plan editor in the Sites tab. LPCN `0xFFF` is the "absolute
  channel follows" case (`pdu.rs:346`).
- Emit status from C_ALOHA/C_BCAST SysCode: model name, network (site
  number − 1), colour code, control channel. The same SysCode is also in
  ShortLc `C_SYS_Parms` (`pdu.rs:676-710`), which is decoded today; use it
  when the CSBK broadcast is missed.
- Decode C_BCAST announcement 5 (`Chan_Freq`) and 6 (`Adjacent_Site`). Today
  both are kept only as `ann`/`parms1`/`parms2` (`pdu.rs:373-380`, names at
  `pdu.rs:423-435`); the frequency and neighbour payloads are lost.
- Grant-opdate CSBKs beyond the basic table B.1 grants are not parsed; a
  missed update leaves a call's channel stale. Add them as a grant refresh.
- Decode P_CLEAR as call end/refresh; use the emergency bit.
- Capacity Plus's activity/rest-channel info is in CSBK opcode 62 / short-LC
  activity (`pdu.rs:637-653`); keep it as vendor status, not as a standard
  grant.
- Talker alias: DMR has a talker-alias PDU; confirm the exact opcode/format
  against SDRTrunk/DSD-FME before implementing.
- Capacity Plus / Connect Plus are proprietary; do not pretend to support
  them. If a control channel is recognised only by a vendor CSBK, show
  `DMR (vendor)` and keep the raw signalling tab.
- Tests: extend `dmr_sweep` or add a Tier III simulator with Chan_Freq,
  grants, clears and emergency.

### 9.3 NXDN

- Implement CAC decoding in `crates/declab-pmr/src/nxdn/`: message type,
  source/destination, group/private, channel, emergency, encryption, site/
  system identity. Today the RCCH path parses only the LICH (frame type and
  RF channel); it does not read the CAC message itself, so there is no
  source/destination or grant data at all.
- Convert VCALL/DCALL/CC_VCALL/CAC messages into grants; map channel numbers
  to frequencies with the site's band plan (manual where needed).
- Emit status and aliases if NXDN carries them.
- Tests: a `nxdn_trunk_make` simulator is required; there is no CAC coverage
  today.

### 9.4 TETRA

- Emit `TrunkStatus` from cell info (MCC, MNC, colour code, LA, main carrier)
  and from the MAC's broadcast/control activity.
- Emit `TrunkGrant` from `D-SETUP` and `D-TX GRANTED`, with call id, group/
  private, calling party, timeslot/grant, encryption, and
  `same_carrier = true`. `D-SETUP`'s priority field is parsed then discarded
  in the adapter today; carry it through. `ChanAlloc` carries a carrier and
  extension (`crates/declab-pmr/src/tetra/mac.rs`) but is not converted to a
  frequency; start by treating all grants as the current carrier, and add a
  carrier mapping only when a different carrier is actually seen.
- Emit `TrunkCallEvent` for call start/talker/end from setup/connect/tx
  ceased/release. The receiver's `sync` state is not cleared in `reset()`;
  fix that before trusting a call across a retune.
- `FocusCall`: the TETRA receiver already decodes all traffic slots on the
  carrier; the command tells it which call to surface/mark, and the GUI
  highlights that call rather than opening a new VFO. If a grant names a
  different carrier, it can become a normal frequency follow.
- Neighbours from D-NWRK-BROADCAST feed the Sites tab (already parsed).
- Tests: extend `tetra_make` with two calls, a timeslot change and a
  neighbour cell.

### 9.5 Conventional modes

DMR Tier II, NXDN conventional and P25 conventional already have group/radio
counts in `Heard`. Route those into the same store with a system key derived
from frequency + colour code/NAC/LA, so users can name and tag conventional
talkgroups too. Confirmed in scope: conventional records share the same
store, naming, tags and rules as trunked records, but have no control-channel
status. Follow decisions for conventional calls are `off` by default; a user
can star a conventional talkgroup and the controller follows it only when the
source VFO is locked and a call starts.

## 10. GUI implementation details

### 10.1 Workspace switching

- Add `enum Page { Radio, Trunk }` to `App`; `Page::Radio` is today's view.
- A top-bar button and `View -> Trunk` switch pages.
- On first lock of a system, show the banner; clicking it sets
  `Page::Trunk` and selects that system. Do not auto-switch unless the user
  enables "open trunk automatically" in the Rules tab.
- The band/waterfall are not destroyed, just not laid out, so returning is
  instantaneous and no state is lost.

### 10.2 Table widget

- Use `egui::Grid` for modest tables and `ScrollArea::show_rows` for large
  ones, as `data_tabs::hex` does (`data_tabs.rs:216`). Build a filtered and
  sorted `Vec<RowRef>` once per frame; do not sort inside the row loop.
- Column headers reuse `panels::sort_header` (`panels.rs:565`) and
  `panels::natural` (`panels.rs:591`) for numeric-aware sorting.
- Inline edit: store `Option<(SystemKey, RecordId, String)>` in `TrunkUi`;
  draw a `TextEdit` in the name cell when it matches; Enter commits, Esc
  cancels, clicking elsewhere commits.
- Context menus: `response.context_menu(|ui| ...)` on the row.
- Search: a `TextEdit` with a clear button; match name, ID, tags, notes.
- Filter chips: small toggle buttons, state kept in `TrunkUi` and optionally
  persisted per system.
- Bulk selection: a checkbox column and shift-click range; actions apply to
  the selection.
- Live highlighting: rows that changed since the last frame flash a subtle
  background; live calls show a dot.
- Accessibility: do not rely on colour alone; use `●`, `🔒`, `!` and text.

### 10.3 Editing and naming

- Two independent fields: `name` (user) and `alias` (over the air). The OTA
  alias is set by the decoder and never edited in place; the user name is
  edited inline. Display precedence: `name`, then `alias`, then the canonical
  ID (`TG 4001`, `Radio 1234567`). A "copy OTA alias to name" action and a
  detail view showing both keep the two from being confused.
- Import maps a CSV `name` column to the user name and an `alias` column to
  the OTA alias; omitting either leaves the other untouched.
- A tag is free text plus an optional colour from the existing palette
  (`vfo::COLOURS`) or a small fixed set.
- Notes are single-line in v1, escaped on disk. Multi-line notes are a later
  change (the store format can hold escaped newlines).
- "Merge TG" and "Merge radio" actions for records discovered under two
  identities (e.g., after a system-key migration); confirm and keep the
  chosen record's user data.

### 10.4 Live view

- A `VecDeque<Activity>` capped at a few hundred entries, fed by
  `TrunkReport`. Each entry has a stable id for selection.
- Active calls are derived from start/end events and grant refreshes; a call
  with no audio for `hang_s` is shown as "ended (no audio)".
- Buttons operate through the store's manual overrides, not by mutating
  rules: `Follow once`, `Hold`, `Ignore once`.
- `Tune control` sets the main VFO's centre/chan to the control frequency;
  it must not disturb follower VFOs.

### 10.5 Persistence scheduling

- `TrunkStore::apply` returns whether user-visible data changed.
- On change set `trunk_dirty = true` and `trunk_save_due = now + 2 s`.
- In `update`, if due and dirty, save; on `on_exit`, save immediately.
- Save errors go to the existing log/status area and never block the UI.
- A screenshot run must not write prefs or trunk files; reuse `saving`.

## 11. Migration and compatibility

- Old `Follow` events from decoders are converted by the store into a
  `TrunkGrant` with an `Unknown` identity and `hz`; the old follow path keeps
  working while each protocol is migrated.
- `follow_calls` pref maps to `mode=all`/`off`.
- `Heard` remains and is still sent; the new store does not depend on it.
- Once all four modes emit `TrunkReport`, remove `Sink::follow` and
  `Host::take_follows`, update DESIGN §34, and note the break in the
  changelog.
- The GUI's old `follow_notes` deque is replaced by the workspace's activity
  feed, but the rail keeps a short note line for users who never open the
  page.

## 12. Milestones

Every milestone must leave the tree building and tests green.

### M0: Foundations and P25 phase 1 read-only
- Add `declab-api` types, `Sink::trunk`, engine queue and `Host::take_trunk`.
- Add `crates/declab-trunk` with model, store ingestion, system key, P25
  record insertion, and persistence round-trip.
- P25 phase 1 emits status, grants, calls, identity; `voice` merges.
- GUI drains reports into the store and shows a read-only Trunk page with
  Live and Talkgroups/Radios tables (dedicated page, per the agreed design).
- No rule-driven following yet; old follow path still runs.
- Tests: store, persistence, P25 event conversion, engine queue.

### M1: Rules and selective follow
- Rule model, decision engine, preemption, hang, de-duplication. Default mode
  is `selected`; old `follow_calls=1` migrates to `all`, `0` to `off`.
- GUI executes actions; `Following` gains system/group/unit/priority.
- Follow star, lockout, priority and bulk edit in the tables.
- Replace `App::follow_calls`; fix the `start`/`choose_decoder` follower-flag
  bugs.
- Tests: rule matrix, preemption, no-eviction-of-user-VFO, hang, TETRA-style
  same-carrier decisions.

### M2: Full workspace UX
- Sites, History, Signalling, Rules tabs; filtering, search, sorting, inline
  editing, tags, notes, import/export CSV.
- Banner on new-system discovery, top-bar button, rail `CC` badge; the page
  is always reachable without the banner.
- Basic per-call WAV recording on follower VFOs (the engine already exposes
  `write_vfo_audio`), with filename collision handling and close-on-end.
- Headless GUI tests for editing and follow toggles.
- Performance pass with 5,000 TG and 20,000 radio records.

### M2.5: P25 phase 2 control channel (LCCH)
- Add an LCCH parser to `p25p2` (the receiver is traffic-only today).
- Emit the same phase 2 status/grants as phase 1 where the LCCH carries them;
  seed followers as today.
- Simulator and tests. This can follow M2 or M3 depending on whether a real
  TDMA control channel is available to test against.

### M3: DMR Tier III
- Chan_Freq and Adjacent_Site announcements, C_SYS_Parms fallback, grant and
  clear conversion, grant updates, status, vendor fallback.
- Tier III simulator and tests (`dmr_make` already has a CC; extend it).

### M4: NXDN CAC
- CAC parser, grant/status conversion, band plan, simulator and tests.

### M5: TETRA call focus
- Status/grants/call events, `FocusCall`, call highlighting, neighbour/site
  integration, simulator and tests.

### M6: Polish
- OTA aliases where confirmed, TETRA per-call recording through `FocusCall`,
  CLI trunk mode (optional), DESIGN section, user documentation.

## 13. Testing

- Unit tests in `declab-trunk`: key generation and migration, rule matrix,
  de-duplication, preemption, hang, escaping, atomic save, load of a
  truncated file, CSV round trip, merge of duplicate records, recording
  filename generation (collision, unsafe characters).
- Decoder tests: each mode's event conversion against simulator blocks;
  P25 already has a trunk test, DMR/NXDN/TETRA need new ones.
- Engine tests: `take_trunk` drains per VFO, no loss under a slow reader,
  cap behaviour, `Command::Trunk` reaches the right mode.
- GUI headless tests via `sim.rs`: open a control channel, banner appears,
  select TG, follow star produces a follower, closing hangs, editing a name
  saves and reloads. `App` is built from `Options` and is not constructible
  from `sim.rs` today, so extract pure table/editor functions and test those;
  add screenshots for the overall page shape.
- Regression: conventional voice still shows the Heard tab; ISM/LoRa tabs
  unaffected; screenshot mode writes nothing.
- Performance: the store applies a few hundred grants a second at most; the
  cost is UI table layout, so test with large synthetic records.
- Manual: P25 simulator, then a real DMR Tier III and TETRA capture if
  available. The plan must not claim real-system verification until it
  happens.

## 14. Risks and mitigations

| Risk | Mitigation |
|---|---|
| DMR LPCN has no standard over-the-air band plan | Decode Chan_Freq, allow a manual band plan, show unresolved channels without pretending they can be followed. |
| NXDN CAC is a new decoder-sized task | Ship NXDN last; keep its status/unknown signalling useful meanwhile. |
| TETRA does not fit the VFO-follow model | Model grants as same-carrier calls from the start; add `FocusCall`. |
| Persistent store gets corrupted or grows forever | Atomic writes, schema header, caps on call history, per-record caps, load ignores bad lines. |
| User edits lost on crash | Debounced save plus save on exit; optional immediate save on name commit. |
| Too many records make the UI slow | Filtered/sorted cache once per frame, virtualised rows, no per-row allocation of large strings. |
| Multiple control channels contend for 8 VFOs | Priority rules, explicit system selection, "follow only this system" toggle, clear missed reasons. |
| System key changes after identity is learned | Merge/migration with alias, never fork silently. |
| New API disturbs existing mode adapters | Keep `Follow` as a shim until all modes emit reports; migrate one mode per milestone. |

## 15. Questions

### Answered (2026-11-25)

1. **Workspace location:** dedicated page in the main window.
2. **Protocol order:** P25 first (phase 1, then phase 2 LCCH), then DMR
   Tier III, then NXDN, then TETRA.
3. **NXDN CAC:** after the UI/store/rules are proven; not a first-release
   blocker.
4. **Persistence format:** per-system `key=value` files, no new dependency.
5. **Default follow mode:** `selected`.
6. **TETRA follow:** focus the call/timeslot on the same carrier.

7. **Rule precedence:** Never/lockout vetoes, then Always, then system mode.
8. **Conventional modes:** share the store and UI.
9. **Call history:** counters and timestamps only; session log.
10. **Recording:** one WAV per followed call.
11. **Multiple systems:** yes, global defaults plus per-system overrides.
12. **Hold:** stops all automatic following until released.
13. **Signalling:** decoded message log with unknown fields and raw bytes.
14. **Reverse-engineering flags:** confidence (unknown/suspected/confirmed)
    in addition to names, tags and notes.
15. **Imports:** documented generic CSV.
16. **Recordings directory:** a separate trunk recordings folder.
17. **Names:** two fields per record — a user-defined `name` and an
    auto-filled over-the-air `alias`; both are kept and shown.
18. **Banner:** on discovery of a new system (the first time its key is seen
    in the store), not on every re-lock.

### Notes on the two name-related and banner decisions

**Two name fields.** Every talkgroup and radio record carries two independent
strings: `name` (user-defined, editable) and `alias` (over-the-air,
auto-filled). A `TrunkAlias` event writes `alias`; the table edits `name`.
Display precedence is `name`, then `alias`, then the canonical ID. This keeps
an observed alias even after the user names the record, and "copy OTA alias to
name" is a one-click convenience rather than a destructive override.

Which protocol actually fills `alias`:

- **DMR talker alias — most valuable, moderate work.** Motorola's alias is
  proprietary (not in ETSI TS 102 361). It arrives as a Data Header / UDT and
  is reassembled from several blocks, with UTF-8 or UTF-16 text. Today
  `declab-pmr/src/dmr` keeps `C_UDTHD`/`C_UDTHU` as names only
  (`pdu.rs:402-403`), has no multi-block CSBK (MBC) reassembly, and leaves
  `FullLc::Other` alias bytes unparsed. The layout should be checked against
  SDRTrunk and DSD-FME (both GPL, already the reference for DMR here) before
  implementing.
- **P25 unit alias — usually not available.** P25 has no standard over-the-air
  subscriber alias in phase 1; what exists is vendor-specific, and phase 2 is
  similar. Implement only once a real capture with a confirmed format is in
  hand.
- **TETRA — essentially none.** The air interface carries numeric SSI/TSI only;
  names live in the home location register and are not broadcast.
- **NXDN — not standard.** IDAS/NEXEDGE do not broadcast a standard alias.

So DMR talker alias is the first (and likely only) OTA alias to land; P25 is
gated on a capture, TETRA and NXDN stay empty. The two-field model means this
is purely additive.

**Banner on discovery.** The banner is shown only when a new system record is
created (a system key the store has never seen), and is dismissed/remembered
by marking that system as announced. A re-lock of an already-known system does
not re-show it. The Trunk button and the rail `CC` badge remain always
available, so a known system is still reachable without a banner. If the store
file is deleted or a genuinely different system appears, the banner shows
again because the key is new.

## 16. References

- `crates/declab-api/src/lib.rs`: `Sink`, `Follow`, `Heard`, `Command`, `Panel`.
- `crates/declab-engine/src/host.rs`: VFO workers, follow queue, speaker.
- `apps/declab-gui/src/main.rs`: `follow_calls`, slots, save/load prefs.
- `apps/declab-gui/src/vfo.rs`: rail and `Following`.
- `apps/declab-gui/src/panels.rs`: `heard`, sortable tables.
- `apps/declab-gui/src/data_tabs.rs`: Heard/Hex/LRRP/IP tabs.
- `crates/declab-decoders/src/{voice,p25,p25p2,dmr,nxdn,tetra}.rs`: adapters.
- `crates/declab-pmr/src/{p25,dmr,nxdn,tetra}`: protocol parsers.
- `docs/DESIGN.md` §19 (Heard list) and §34 (following trunked calls).
- GopherTrunk field guide (https://gophertrunk.org/reference/): documented
  protocol items for digital radio (vendor TSBKs, Motorola talker alias,
  TDMA framing); collected notes in `docs/references/`.
