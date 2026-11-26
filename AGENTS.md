# AGENTS.md

DecLAB is a GPL-3.0-or-later, pure-Rust SDR receiver: one egui GUI and one CLI
that decode DVB-T/T2, DVB-S/S2/S2X, DAB/DAB+, analog FM/AM/SSB/CW, POCSAG/FLEX,
ISM devices, LoRa meshes and digital voice (DMR, NXDN, P25, TETRA). Cargo
workspace, edition 2024, minimum Rust 1.95.

`docs/DESIGN.md` (1500+ lines) is the architectural source of truth: milestones,
measured CPU figures, per-decoder design notes, and the rationale behind
non-obvious choices. Read the relevant section before changing a decoder. The
document says to update it when a decision changes.

GopherTrunk (https://gophertrunk.org/) is the source of record for
reverse-engineered digital-radio protocol documentation: its Field Guide
(`/reference/`) documents the layouts the published specs hide (vendor
opcodes, talker alias, TDMA framing). Its Apache-2.0 source may be ported
with attribution; collected notes live in `docs/references/`.

## Commands

```bash
cargo run --release -p declab-gui                  # GUI
cargo run --release -p declab-cli -- list          # decoders and their ids
cargo run --release -p declab-cli -- selftest wfm  # one decoder on synthetic noise
cargo run --release -p declab-cli -- run dab --file capture.cs8 --service "classic fm" --wav out.wav
cargo test -p <crate>                              # unit + integration tests
cargo test --workspace                             # all tests
```

`declab` (not `declab-cli`) is the CLI binary name; `declab-gui` is the GUI
binary. Both are in `apps/`.

Examples are the main way to exercise single receivers outside the GUI/tests:

```bash
cargo run --release -p declab-pmr --example dmr_sweep -- 4 0
cargo run --release -p declab-pmr --example tetra_file -- FILE.cs8
cargo run --release -p declab-ism --example ism_make -- out/sim_ism_433.920MHz_2500ksps.cs8
```

Portable Windows build (static CRT, single exe, output in `exe/`):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-portable.ps1
```

GUI smoke test / screenshot mode (opens, runs, saves PNG, exits; does not touch
prefs):

```bash
cargo run --release -p declab-gui -- capture.cs8 --screenshot out.png --after 4
```

## Repository map

| Area | Purpose |
|---|---|
| `apps/declab-gui` | egui/eframe GUI. `main.rs` is large; view code is split into `band.rs`, `waterfall.rs`, `wheel.rs`, `panels.rs`, `vfo.rs`, `player.rs`, `settings.rs`, `data_tabs.rs`, etc. `sim.rs` is a headless egui harness for gesture tests. |
| `apps/declab-cli` | `list`, `selftest`, `run`. Options are parsed loosely by a small `Opts` helper; no clap. |
| `crates/declab-api` | Decoder plug-in traits: `DecoderFactory`, `Decoder`, `Sink`, `Block`, `InputSpec`, `Command`, `Panel`, plus `Family` and `DecoderInfo`. |
| `crates/declab-decoders` | The in-tree plug-in adapters and the static `ALL` registry. One file per decoder. |
| `crates/declab-engine` | Host: source thread, DDC/resampler, one worker per VFO, waterfall, sound out, TS hub, auto-record. |
| `crates/declab-io` | Radios and files: IQ file replay, HackRF, Airspy, RTL-SDR, Pluto, Fobos, SDRplay, USRP, network IQ, DecSAT remote link. |
| `crates/declab-core`, `declab-dsp` | Shared types and DSP building blocks (DDC, resampler, FIR, AGC, DC). |
| `crates/declab-*` | DecLAB's own decoders/DSP: `pmr`, `pagers`, `ism`, `lora`. |
| `crates/decdvbt-*` | Imported DVB-T/T2 stack (from DecDVB-T). |
| `crates/decdab-*` | Imported DAB/DAB+ stack (from DecDAB). |
| `crates/decsat-*` | Imported DVB-S stack (from DecSAT). |
| `third_party/libxaac` | Git submodule, Apache-2.0 AAC decoder used for DAB+. |
| `third_party/tetra-acelp` | Vendored MIT/Apache TETRA ACELP codec; path dependency, tables committed. |
| `tools/` | `make_fm.py` synthetic FM band, `rds_look.py` RDS inspector. |
| `docs/DESIGN.md` | Design decisions, measurements, per-decoder notes. |
| `scripts/build-portable.ps1` | Windows portable build. |

Imported stack prefixes are meaningful: `declab-` is maintained here; `decdvbt-`,
`decdab-` and `decsat-` are copies from other projects with their own histories.
Do not refactor those casually; a change there diverges from the upstream project.
`docs/DESIGN.md` section 2 explains which crate came from where.

## Architecture

Data flow:

```text
IqSource (file or radio)
  -> source thread: DC/image correction, waterfall, level
  -> per-VFO worker: DDC + rational resampler to InputSpec
  -> Box<dyn Decoder>::process(&Block, &mut Sink)
  -> Sink (TS, IP, audio, services, card, scopes, measurements, follows)
  -> host: TS hub/player, PCAP writer, sound card, GUI tabs
```

Key points:

- The host down-converts and resamples to the decoder's `InputSpec`, so a
  decoder only sees the rate/bandwidth it asks for. `sample_rate: None` passes
  the source samples untouched.
- Each VFO has its own worker thread and down-converter. `MAX_VFOS` is 8.
  Live sources drop blocks when behind; files wait, so CLI decoding is lossless.
- `Block` carries tuning, `first_sample`, `dropped_before` and a `generation`
  counter. A decoder holding lock should drop state when `generation` changes.
- `Sink` is drained after every `process` call and its vectors keep capacity.
  Clear it with `Sink::clear`; do not rebuild it per block.
- GUI panels run on the GUI thread and communicate with decoder workers only
  through `Command` and `Sink::custom`. Never share decoder state directly.
- `Sink::follow` is how a trunking control channel asks the GUI to open a VFO on
  a grant. `Host::take_follows` collects these.
- Prefs are `key=value` lines in `%APPDATA%\DecLAB\prefs.txt`
  (`~/.config/declab/prefs.txt`). A missing or unreadable file is normal.

## Adding a decoder

1. Copy `crates/declab-decoders/src/level.rs` into a new file.
2. Implement `DecoderFactory` and `Decoder`.
3. Add `mod yourfile;` in `crates/declab-decoders/src/lib.rs` and one entry to
   `ALL`.
4. Put heavy DSP in its own `crates/declab-*` crate, wrapped by the adapter file.

`ALL` is the single registration point. Decoder ids are stable, lowercase and
used in prefs and on the command line.

## Conventions

- Nearly every source file starts with `// made by CasualArclamp` (the imported
  `decdab-data` crate and `third_party/tetra-acelp` are the main exceptions).
  Keep the header when editing files that have it.
- Every `.rs` file has a `//!` module doc explaining what it is and why. Comments
  are prose and explain rationale, standards and measured tradeoffs, not syntax.
  Existing prose uses em dashes freely; match the surrounding file rather than
  normalizing punctuation.
- Spelling is mixed British/American, but comments lean British: `centre`,
  `colour`, `behaviour`, `licence`. Match the file you are editing.
- No rustfmt/clippy config and no CI in this repository. Match surrounding style
  manually; there is no formatter gate.
- Error handling: library code uses `thiserror`; binaries use `anyhow` with
  `context`. Avoid `unwrap` in library paths except where an invariant is truly
  internal.
- Specs and standard clause numbers are cited in comments and module docs
  (ETSI, ISO, rtl_433/gr-lora_sdr/OP25 sources). Preserve those citations.
- The workspace `Cargo.toml` opts every DSP-heavy crate into `opt-level = 3`
  even in dev. If you add a new DSP crate, add it to the relevant
  `[profile.dev.package.*]` list or its tests become unusably slow.

## Testing

- Unit tests live beside the code. Integration tests are in
  `crates/declab-engine/tests/`.
- Most receiver verification uses simulators, not real captures. Examples named
  `*_make` generate IQ (`ism_make`, `lora_make`, `dmr_make`, `nxdn_make`,
  `p25_make`, `p25p2_make`, `p25_trunk_make`, `tetra_make`, `pocsag_make`,
  `sat_make`); `*_sweep` sweeps SNR/offset thresholds; `filetest`/`*_file` decode
  an existing capture.
- Real captures and generated IQ are never committed (`out/`, `captures/`, and
  `*.cs8`, `*.cs16`, `*.cf32`, `*.iq`, `*.ts` are gitignored).
- Some tests silently skip when their generated input is absent, for example
  `crates/declab-engine/tests/multi_vfo.rs` needs
  `out/sim_fm_98.000MHz_10Msps.cs8` from `tools/make_fm.py`. A green test run
  does not prove those paths ran.
- `env!("CARGO_MANIFEST_DIR")` is used to locate `../../out/...` fixtures.
- The GUI gesture tests run headless through `apps/declab-gui/src/sim.rs`; use
  them as the pattern for UI behavior tests.
- Many decoders have only been verified in simulation. Do not assume a real
  on-air capture exists; `docs/DESIGN.md` says explicitly which modes have not
  been tried live.

## Gotchas

- The `third_party/libxaac` submodule is required. If it is missing, `decsat-xaac-sys`
  panics at build time with the exact `git submodule update --init` command.
- Building audio needs ALSA headers on Linux (`libasound2-dev`); `cpal` is
  compiled through `decdvbt-audio`.
- Radio features are optional on `declab-io` but enabled by default on both apps.
  `declab-cli` builds `declab-api` and `declab-decoders` with
  `default-features = false`; the `ui` feature controls egui panels.
- GUI rendering is eframe's `glow` backend, not wgpu. `winit` is re-enabled
  separately on Linux so no X11/Wayland dev packages are needed.
- On Windows the GUI uses `windows_subsystem = "windows"`; `parent_console.rs`
  restores stdout/stderr when launched from a shell.
- DVB TV playback shells out to `ffmpeg` at runtime; it is not a Rust
  dependency.
- IQ format is inferred from the file extension (`.cs8`, `.cu8`, `.cs16`,
  `.cf32`, `.wav`, ...), and center frequency/rate can be parsed from names like
  `x_98.000MHz_10Msps.cs8`. See `declab-io/src/file.rs`.
- Fobos and SDRplay libraries are loaded at runtime; override their paths with
  `DECLAB_FOBOS_LIB` and `DECLAB_SDRPLAY_LIB`.
- `*_ref` reference clones of rtl_433, gr-lora_sdr, OP25, DSD-FME, etc. live
  outside the repository and must never be committed. Ported code carries its
  upstream licence and attribution in each file.
- TETRA ACELP speech is native: `third_party/tetra-acelp` (vendored clean-room
  codec) plus `declab-pmr/src/tetra/speech_channel.rs` (TCH/S channel decode).
  `third_party/tetra-acelp/src/tables.rs` is generated from the ETSI reference
  archive and is committed so the build works offline.
