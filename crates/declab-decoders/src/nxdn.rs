// made by CasualArclamp
//! NXDN48 (6.25 kHz) and NXDN96 (12.5 kHz) conventional voice, from
//! `crates/declab-pmr`: calls (who, to which talkgroup, how long, the
//! voice BER) from FACCH1 and the SACCH superframe, the RAN, and voice
//! through the AMBE+2 vocoder at 48 kHz.
//!
//! Type C trunking control channels: the CAC decodes (SRV_INFO, SITE_INFO,
//! CCH_INFO, ADJ_SITE_INFO, VCALL_ASSGN), a system/site identity comes from
//! its location id, and grants carry a channel number the site's direct
//! frequency assignment (CA_INFO) turns into Hz; channel-number systems
//! without an import keep the raw number, as DMR's LPCNs do.
//!
//! Scope "Symbols": the soft symbols of the latest frames, four bands.

use std::collections::VecDeque;
use crate::heard::{HeardList, LastCall};

use declab_api::{
    Audio, Block, Card, Decoder, DecoderFactory, DecoderInfo, Family, Gauge, InputSpec, Iq, Lock,
    Sink, TrunkChannel, TrunkGrant, TrunkIdentity, TrunkProtocol, TrunkSignal, TrunkSite,
    TrunkStatus,
};
use declab_pmr::nxdn::receiver::{RATE, SNR_GATE_DB};
use declab_pmr::nxdn::{CacMsg, Event, Message, Mode, Receiver};
use declab_pmr::vocoder::ambe2::{self, FrameKind};
use declab_pmr::vocoder::{Ambe2Decoder, Upsample6};

const RECENT: usize = 8;
const SYMBOL_POINTS: usize = 384;
/// A call with no voice for this long has ended (its release was lost).
const CALL_TIMEOUT_S: f64 = 1.0;

/// NXDN48 or NXDN96.
pub struct Factory(pub Mode);

impl DecoderFactory for Factory {
    fn info(&self) -> DecoderInfo {
        let (id, summary) = match self.0 {
            Mode::Nxdn48 => (
                "nxdn",
                "NXDN48 (6.25 kHz): conventional voice and the Type C trunking control channel",
            ),
            Mode::Nxdn96 => (
                "nxdn96",
                "NXDN96 (12.5 kHz): conventional voice and the Type C trunking control channel",
            ),
        };
        DecoderInfo {
            id,
            name: self.0.name(),
            family: Family::Voice,
            standard: "NXDN (layouts after MMDVMHost and SDRTrunk)",
            summary,
        }
    }

    fn input(&self, _source_rate: f64) -> InputSpec {
        // The receiver filters to its own narrower low-pass; the host keeps
        // the neighbours out.
        InputSpec {
            sample_rate: Some(RATE),
            bandwidth_hz: self.0.channel_hz(),
            block_len: 2_400,
        }
    }

    fn create(&self) -> Box<dyn Decoder> {
        Box::new(Nxdn::new(self.0))
    }

    fn default_scope(&self) -> &'static str {
        "Symbols"
    }

    #[cfg(feature = "ui")]
    fn panel(&self) -> Option<Box<dyn declab_api::Panel>> {
        Some(Box::new(crate::gate_panel::GatePanel {
            gates: vec![gate(self.0)],
        }))
    }
}

/// NXDN's SNR gate for the settings panel, with its measured figures.
#[cfg(feature = "ui")]
pub(crate) fn gate(mode: Mode) -> crate::gate_panel::Gate {
    // The best fit two minutes of noise made (`nxdn_sweep`).
    let noise_max = if mode == Mode::Nxdn48 { 7.4 } else { 8.0 };
    crate::gate_panel::Gate {
        label: mode.name(),
        key: "snr_gate",
        db: SNR_GATE_DB,
        noise_max,
        real_median: 11.0,
    }
}

/// A call in a few characters, for the headline: "TG 77 ← 1234".
fn short(msg: &Message) -> String {
    match msg.call() {
        Some((s, d, true)) => format!("TG {d} ← {s}"),
        Some((s, d, false)) => format!("{s} → {d}"),
        None => msg.to_string(),
    }
}

struct Call {
    msg: Message,
    start_s: f64,
    last_s: f64,
    frames: u64,
    errors: u64,
}

struct Nxdn {
    mode: Mode,
    rx: Receiver,
    events: Vec<Event>,
    call: Option<Call>,
    recent: VecDeque<(String, String)>,
    now_s: f64,
    heard: HeardList,
    since_report: usize,
    sym_hist: VecDeque<f32>,
    vocoder: Ambe2Decoder,
    up: Upsample6,
    frames_out: u64,
    pcm8: Vec<f32>,
    pcm48: Vec<f32>,
    control_frames: u64,
    /// When the latest control channel frame came, s.
    control_s: f64,
    /// The channel's RF frequency (the block's 0 Hz), Hz.
    control_hz: f64,
    /// The last call that ended, for the card between calls.
    last_call: Option<LastCall>,
    /// The system and site of the control channel, from a CAC location id.
    sys_code: Option<u32>,
    site_code: Option<u32>,
    /// Its category, for the log ("global", "regional", "local").
    category: String,
    /// The band plan, from SITE_INFO's channel access information: the radio
    /// channel notation (1: direct frequency assignment), the base frequency
    /// index and the step index.
    rcn: u8,
    base: u8,
    step: u8,
    /// The tuner's frequency error, measured where the control channel says
    /// it is (CCH_INFO's OFN) against where the decoder sees it — the P25
    /// lesson: a few kHz of error opens followers that never lock.
    freq_correction: f64,
    /// The last trunk status sent, to avoid repeating it.
    last_status: Option<TrunkStatus>,
    /// The last CAC text of each kind logged, so a control channel's steady
    /// repeats are logged once. `CacMsg` texts start with the type, which is
    /// enough to tell the kinds apart.
    last_cac: Option<String>,
    /// When the latest CAC message came, s.
    cac_s: f64,
}

impl Nxdn {
    fn new(mode: Mode) -> Self {
        let mut rx = Receiver::for_mode(mode);
        rx.enable_tap(true);
        Nxdn {
            mode,
            rx,
            events: Vec::new(),
            call: None,
            recent: VecDeque::new(),
            now_s: 0.0,
            heard: HeardList::default(),
            since_report: 0,
            sym_hist: VecDeque::new(),
            vocoder: Ambe2Decoder::new(),
            up: Upsample6::new(),
            frames_out: 0,
            pcm8: Vec::with_capacity(4 * ambe2::FRAME),
            pcm48: Vec::with_capacity(24 * ambe2::FRAME),
            control_frames: 0,
            control_s: f64::NEG_INFINITY,
            control_hz: 0.0,
            last_call: None,
            sys_code: None,
            site_code: None,
            category: String::new(),
            rcn: 0,
            base: 0,
            step: 0,
            freq_correction: 0.0,
            last_status: None,
            last_cac: None,
            cac_s: f64::NEG_INFINITY,
        }
    }

    fn note(&mut self, value: String, out: &mut Sink) {
        out.log(value.clone());
        self.recent.push_front((self.mode.name().into(), value));
        self.recent.truncate(RECENT);
    }

    fn start_call(&mut self, msg: Message, out: &mut Sink) {
        if self
            .call
            .as_ref()
            .is_some_and(|c| c.msg.call() == msg.call())
        {
            return;
        }
        self.end_call(out);
        self.note(msg.to_string(), out);
        self.vocoder.reset();
        self.up.reset();
        self.call = Some(Call {
            msg,
            start_s: self.now_s,
            last_s: self.now_s,
            frames: 0,
            errors: 0,
        });
        if let Some((name, src)) = self.heard_call() {
            self.heard.start(self.now_s, &name, "", Some(&src), false);
        }
    }

    /// The call for the heard list: its group and who.
    fn heard_call(&self) -> Option<(String, String)> {
        let (src, dst, group) = self.call.as_ref()?.msg.call()?;
        let name = if group {
            format!("TG {dst}")
        } else {
            format!("private {dst}")
        };
        Some((name, src.to_string()))
    }

    fn end_call(&mut self, out: &mut Sink) {
        if let Some((name, _)) = self.heard_call() {
            self.heard.end(&name);
        }
        if let Some(c) = self.call.take() {
            let ber = 100.0 * c.errors as f64 / (c.frames * 46).max(1) as f64;
            self.last_call = Some(LastCall {
                what: short(&c.msg),
                end_s: c.last_s,
                // From the speech (20 ms a frame): a file's blocks make the
                // stream clock too coarse to time a short call by.
                len_s: c.frames as f64 * 0.02,
                ber,
            });
            out.log(format!(
                "end of {} after {:.1} s, {} voice frames, BER {ber:.2} %",
                c.msg,
                c.last_s - c.start_s,
                c.frames
            ));
        }
    }

    fn voice(&mut self, frames: &[declab_pmr::dmr::ambe::AmbeFrame], out: &mut Sink) {
        if let Some(c) = &mut self.call {
            c.frames += frames.len() as u64;
            c.errors += frames.iter().map(|f| u64::from(f.errors)).sum::<u64>();
            c.last_s = self.now_s;
        }
        if let Some((name, src)) = self.heard_call() {
            // 20 ms a frame.
            let speech = 0.02 * frames.len() as f64;
            self.heard
                .talk(self.now_s, &name, "", Some(&src), false, speech);
        }
        self.pcm8.clear();
        let mut buf = [0f32; ambe2::FRAME];
        for f in frames {
            if self.vocoder.decode(&f.bits, f.data_errors, &mut buf) != FrameKind::Erasure {
                self.frames_out += 1;
            }
            self.pcm8.extend_from_slice(&buf);
        }
        self.pcm48.clear();
        self.up.process(&self.pcm8, &mut self.pcm48);
        out.audio.push(Audio {
            service: 0,
            sample_rate: 48_000,
            channels: 1,
            samples: self.pcm48.clone(),
        });
    }

    /// The system identity as it stands, for the trunk store.
    fn identity(&self) -> TrunkIdentity {
        TrunkIdentity {
            protocol: TrunkProtocol::Nxdn,
            system_id: u16::try_from(self.sys_code.unwrap_or(0)).ok(),
            site: u8::try_from(self.site_code.unwrap_or(0)).ok(),
            control_hz: self.control_hz,
            ..TrunkIdentity::default()
        }
    }

    /// Note the identity a CAC location id announces (NXDN TS 1-A 6.5.2,
    /// via `CacMsg::location`).
    fn location(&mut self, at: usize, msg: &CacMsg) {
        if let Some((cat, sys, site)) = msg.location(at) {
            self.category = match cat {
                1 => "local".to_string(),
                2 => "regional".to_string(),
                _ => "global".to_string(),
            };
            self.sys_code = Some(sys);
            self.site_code = Some(site);
        }
    }

    /// A channel number to Hz, through the site's direct frequency
    /// assignment (NXDN TS 1-A 6.5.36: base 100/330/400/750 MHz, step
    /// 1.25/3.125 kHz). Channel-number systems need the trunk store's band
    /// plan (or an import) instead.
    /// The band plan's step, Hz (NXDN TS 1-A 6.5.36).
    fn dfa_step_hz(&self) -> f64 {
        match self.step {
            2 => 1250.0,
            3 => 3125.0,
            _ => 0.0,
        }
    }

    fn chan_hz(&self, channel: u32) -> Option<f64> {
        if self.rcn != 1 {
            return None;
        }
        let base = match self.base {
            1 => 100_000_000.0,
            2 => 330_000_000.0,
            3 => 400_000_000.0,
            4 => 750_000_000.0,
            _ => return None,
        };
        let step = self.dfa_step_hz();
        if step == 0.0 {
            return None;
        }
        Some(base + channel as f64 * step + self.freq_correction)
    }

    /// One decoded control-channel message: identity, band plan, sites and
    /// grants out of it, with its text for the log and the signalling view.
    fn cac(&mut self, ran: u8, msg: &CacMsg, out: &mut Sink) {
        self.cac_s = self.now_s;
        let kind = msg.kind();
        let text = match kind {
            // VCALL_ASSGN (and its dup) and DCALL_ASSGN (ditto): a call
            // granted another channel. The channel is a raw number on
            // channel-number systems, an OFN through the band plan on DFA
            // ones.
            0x04 | 0x05 | 0x0D | 0x0E => {
                let cc = msg.get(8, 8);
                let call_type = msg.get(16, 3);
                let source = msg.get(24, 16);
                let target = msg.get(40, 16);
                let private = call_type == 4;
                let data = matches!(kind, 0x0D | 0x0E);
                // DFA systems name an OFN the band plan resolves; channel
                // systems name a channel number, which the trunk store's
                // band plan resolves (or the raw number is kept).
                let (raw, hz, lpcn) = if self.rcn == 1 {
                    let ofn = msg.get(64, 16);
                    (format!("OFN {ofn}"), self.chan_hz(ofn), Some(ofn as u16))
                } else {
                    let ch = msg.get(62, 10);
                    (format!("channel {ch}"), None, Some(ch as u16))
                };
                let raw_label = raw.clone();
                let grant_kind = match (data, private) {
                    (false, false) => declab_api::GrantKind::GroupVoice,
                    (false, true) => declab_api::GrantKind::PrivateVoice,
                    (true, false) => declab_api::GrantKind::GroupData,
                    (true, true) => declab_api::GrantKind::PrivateData,
                };
                out.trunk.grants.push(TrunkGrant {
                    identity: self.identity(),
                    kind: grant_kind,
                    group: (!private).then_some(target),
                    source: Some(source),
                    target: private.then_some(target),
                    channel: TrunkChannel {
                        hz,
                        raw,
                        slot: None,
                        lpcn,
                        same_carrier: false,
                    },
                    encrypted: false,
                    emergency: cc & 0x80 != 0,
                    priority: None,
                    call: None,
                    at_s: self.now_s,
                });
                format!(
                    "{}grant {}{} → {} on {}",
                    if cc & 0x80 != 0 { "emergency " } else { "" },
                    if private { "" } else { "TG " },
                    target,
                    source,
                    raw_label
                )
            }
            // SRV_INFO: the beacon a control channel repeats constantly. Its
            // location id is the system's identity.
            0x19 => {
                self.location(8, msg);
                let svc = msg.get(32, 16);
                format!(
                    "SRV_INFO {} system {sys} site {site}, services {svc:#06x}",
                    self.category,
                    sys = self.sys_code.unwrap_or(0),
                    site = self.site_code.unwrap_or(0),
                )
            }
            // CCH_INFO: the control channel(s) of this site (or of a DFA
            // site, as OFN/IFN pairs).
            0x1A => {
                self.location(8, msg);
                let sts1 = msg.get(32, 6);
                let (sts2, ch2) = (msg.get(48, 6), msg.get(54, 10));
                if self.rcn == 1 {
                    let ofn1 = msg.get(40, 16);
                    let ifn1 = msg.get(56, 16);
                    if ofn1 != 0 && self.control_hz != 0.0 {
                        // The control channel the VFO is on: where its band
                        // plan puts it versus where the decoder measures it
                        // is the radio's tuning error (up to 20 kHz; beyond
                        // that the numbers are probably not the same plan).
                        let err = self.control_hz - (400_000_000.0
                            + self.dfa_step_hz() * ofn1 as f64
                            + self.freq_correction);
                        if err.abs() < 20_000.0 && (err - self.freq_correction).abs() > 50.0 {
                            out.log(format!(
                                "control channel OFN {ofn1} is {:.2} kHz off the plan",
                                err / 1e3
                            ));
                            self.freq_correction += err;
                        }
                    }
                    let ofn2 = msg.get(72, 16);
                    let ifn2 = msg.get(88, 16);
                    for (n, ofn, ifn) in [(1, ofn1, ifn1), (2, ofn2, ifn2)] {
                        if ofn != 0 {
                            out.trunk.sites.push(TrunkSite {
                                identity: self.identity(),
                                name: format!("control channel {n}"),
                                control_hz: self.chan_hz(ofn),
                                voice_hz: None,
                                detail: format!("OFN {ofn} IFN {ifn}"),
                            });
                        }
                    }
                    format!("CCH_INFO OFN {ofn1} IFN {ifn1} ({sts2:#04x}/{sts1:#04x})")
                } else {
                    let ch1 = msg.get(38, 10);
                    for (n, ch) in [(1, ch1), (2, ch2)] {
                        if ch != 0 {
                            out.trunk.sites.push(TrunkSite {
                                identity: self.identity(),
                                name: format!("control channel {n}"),
                                control_hz: None,
                                voice_hz: None,
                                detail: format!("channel {ch}"),
                            });
                        }
                    }
                    format!("CCH_INFO channels {ch1}/{ch2}")
                }
            }
            // SITE_INFO: the site's own announcement, with the channel
            // access information that is the band plan (6.5.36).
            0x18 => {
                self.location(8, msg);
                let ca = msg.get(88, 24);
                self.rcn = ((ca >> 23) & 1) as u8;
                self.step = ((ca >> 21) & 3) as u8;
                self.base = ((ca >> 18) & 7) as u8;
                for (n, ch) in [(1, msg.get(124, 10)), (2, msg.get(134, 10))] {
                    if ch != 0 {
                        out.trunk.sites.push(TrunkSite {
                            identity: self.identity(),
                            name: format!("control channel {n}"),
                            control_hz: self.chan_hz(ch),
                            voice_hz: None,
                            detail: format!("channel {ch}"),
                        });
                    }
                }
                format!(
                    "SITE_INFO band plan {rcn}/{base}/{step} (RCN/base/step)",
                    rcn = self.rcn,
                    base = self.base,
                    step = self.step,
                )
            }
            // ADJ_SITE_INFO: up to three neighbours, each with its location
            // id and a channel (or an OFN under DFA).
            0x1B => {
                self.location(8, msg);
                let dfa = self.rcn == 1;
                let (site_bits, opt_bits, chan_bits) = if dfa { (24, 6, 16) } else { (24, 6, 10) };
                let bw = |v: u8| {
                    if v == 0 {
                        "6.25 kHz"
                    } else if v == 1 {
                        "12.5 kHz"
                    } else {
                        "reserved"
                    }
                };
                let mut at = 8usize;
                for n in 1..4 {
                    let site = msg.get(at, 24);
                    at += site_bits;
                    let opt = msg.get(at, opt_bits) as u8;
                    at += opt_bits;
                    let (chan, bwv) = if dfa {
                        let b = msg.get(at, 2) as u8;
                        at += 2;
                        (msg.get(at, 16), b)
                    } else {
                        (msg.get(at, 10), 0u8)
                    };
                    at += chan_bits;
                    if opt & 0xF != 0 {
                        let (cat, sys, site_code) = CacMsg::parse_location(site)
                            .unwrap_or((0, 0, 0));
                        out.trunk.sites.push(TrunkSite {
                            identity: self.identity(),
                            name: format!("adjacent site {n}"),
                            control_hz: self.chan_hz(chan),
                            voice_hz: None,
                            detail: format!(
                                "system {sys} site {site_code} ({}) channel {chan}{}",
                                match cat {
                                    1 => "local",
                                    2 => "regional",
                                    _ => "global",
                                },
                                if dfa {
                                    format!(", {}", bw(bwv))
                                } else {
                                    String::new()
                                },
                            ),
                        });
                    }
                }
                format!("ADJ_SITE_INFO ({at} bits)")
            }
            _ => msg.to_string(),
        };
        // A control channel repeats its status; only what changed is news.
        if self.last_cac.as_ref().is_some_and(|last| *last == text) {
            return;
        }
        self.last_cac = Some(text.clone());
        out.log(format!("control channel: {text} (RAN {ran})"));
        out.trunk.signals.push(TrunkSignal {
            identity: self.identity(),
            at_s: self.now_s,
            text,
            raw: msg.0.clone(),
        });
    }

    fn take_events(&mut self, out: &mut Sink) {
        for e in std::mem::take(&mut self.events) {
            match e {
                Event::Facch { msg } | Event::Sacch { msg } => match msg.kind() {
                    0x01 => self.start_call(msg, out),
                    0x08 => self.end_call(out),
                    0x10 => {}
                    _ => self.note(msg.to_string(), out),
                },
                Event::Voice { frames } => self.voice(&frames, out),
                Event::Cac { ran, msg } => self.cac(ran, &msg, out),
                Event::ControlChannel { .. } => {
                    self.control_frames += 1;
                    self.control_s = self.now_s;
                }
            }
        }
        if self
            .call
            .as_ref()
            .is_some_and(|c| self.now_s - c.last_s > CALL_TIMEOUT_S)
        {
            self.end_call(out);
        }
    }

    fn report(&mut self, out: &mut Sink) {
        let st = self.rx.stats.clone();
        out.lock = match (st.locked, &self.call) {
            (false, _) => Lock::Searching,
            (true, Some(_)) => Lock::Locked,
            (true, None) => Lock::Synced,
        };
        // A Type C control channel's status, sent only while CAC messages
        // still come and no conventional call is being decoded, so an idle
        // repeater does not mint a system.
        let cc = st.cacs > 0 && self.call.is_none() && st.locked && self.now_s - self.cac_s < 2.0;
        let had = self.last_status.as_ref().is_some_and(|s| s.locked);
        if cc || had {
            let status = TrunkStatus {
                identity: self.identity(),
                locked: cc,
                control_hz: self.control_hz,
                since_s: self.now_s,
                quality: Some((st.eye_snr_db / 20.0).clamp(0.0, 1.0)),
                control_frames: st.cacs,
            };
            if self.last_status.as_ref() != Some(&status) {
                self.last_status = Some(status.clone());
                out.trunk.status = Some(status);
            }
        }
        if let Some(tap) = self.rx.tap_mut() {
            self.sym_hist.extend(tap.drain(..));
        }
        let over = self.sym_hist.len().saturating_sub(SYMBOL_POINTS);
        self.sym_hist.drain(..over);
        let n = self.sym_hist.len().max(2) as f32 - 1.0;
        let pts: Vec<Iq> = self
            .sym_hist
            .iter()
            .enumerate()
            .map(|(i, &v)| Iq::new(2.0 * i as f32 / n - 1.0, (v / 3.0).clamp(-1.5, 1.5)))
            .collect();
        out.scopes.push(("Symbols", pts));

        let ber = 100.0 * st.voice_bit_errors as f64 / st.voice_bits.max(1) as f64;
        out.measure("Eye SNR", f64::from(st.eye_snr_db), "dB");
        out.measure("Voice BER", ber, "%");
        let state = match (&self.call, st.locked) {
            (Some(_), _) => "call",
            // A stray control frame once must not label a repeater for good.
            (None, true) if self.now_s - self.control_s < 2.0 => "control channel",
            (None, true) => "carrier",
            (None, false) => "searching",
        };
        // Between calls the last one stays up, with its age.
        let headline = match (&self.call, &self.last_call) {
            (Some(c), _) => short(&c.msg),
            (None, Some(l)) => l.headline(),
            (None, None) => state.into(),
        };
        let pair = |k: &str, v: String| (k.to_string(), v);
        out.card = Some(Card {
            title: self.mode.name().into(),
            headline,
            gauge: st.locked.then(|| Gauge {
                label: "eye SNR".into(),
                value_db: st.eye_snr_db,
                need_db: Some(8.0),
                need_label: "voice".into(),
                range: (0.0, 30.0),
            }),
            details: vec![
                pair("state", state.into()),
                pair(
                    "last call",
                    self.last_call.as_ref().map_or("–".into(), |l| l.detail(self.now_s)),
                ),
                pair("RAN", st.ran.map_or("–".into(), |r| r.to_string())),
                pair(
                    "system",
                    match (self.sys_code, self.site_code) {
                        (Some(s), Some(t)) => {
                            format!("{s} site {t} ({})", self.category)
                        }
                        (Some(s), None) => format!("{s} ({})", self.category),
                        _ => "–".into(),
                    },
                ),
                pair("CAC messages", st.cacs.to_string()),
                pair("offset", format!("{:+.0} Hz", st.offset_hz)),
                pair(
                    "voice frames",
                    format!("{} (BER {ber:.2} %)", st.voice_frames),
                ),
                pair(
                    "frames",
                    format!(
                        "{} ({} bad, {} CRC fails)",
                        st.frames, st.frames_bad, st.crc_fail
                    ),
                ),
                pair(
                    "sync",
                    format!(
                        "{:.2} ({:.0} dB)",
                        st.sync_quality,
                        st.sync_snr_db.max(-99.0)
                    ),
                ),
                pair(
                    "SNR gate",
                    format!("{:.0} dB ({} turned away)", self.rx.snr_gate_db, st.gated),
                ),
                pair("spoken", format!("{} frames", self.frames_out)),
                pair("control frames", self.control_frames.to_string()),
            ],
            text: self.recent.iter().cloned().collect(),
        });
    }
}

impl Decoder for Nxdn {
    fn command(&mut self, cmd: declab_api::Command, out: &mut Sink) {
        if let declab_api::Command::Set { key, value } = cmd {
            match (key.as_str(), value.parse::<f32>()) {
                ("snr_gate", Ok(db)) => self.rx.snr_gate_db = db.clamp(0.0, 20.0),
                _ => out.log(format!("nxdn: no setting {key:?} = {value:?}")),
            }
        }
    }

    fn process(&mut self, block: &Block<'_>, out: &mut Sink) {
        self.rx.process(block.iq, &mut self.events);
        self.now_s = (block.first_sample + block.iq.len() as u64) as f64 / block.tuning.sample_rate;
        self.control_hz = block.tuning.center_hz;
        self.take_events(out);
        self.since_report += block.iq.len();
        if self.since_report as f64 >= block.tuning.sample_rate / 10.0 {
            self.since_report = 0;
            self.report(out);
            self.heard.report(self.now_s, out);
        }
    }

    fn reset(&mut self) {
        self.rx.reset();
        self.heard.clear();
        self.call = None;
        self.last_call = None;
        self.sym_hist.clear();
        self.last_status = None;
        self.last_cac = None;
        self.sys_code = None;
        self.site_code = None;
        self.rcn = 0;
        self.base = 0;
        self.step = 0;
        self.freq_correction = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use declab_api::Tuning;
    use declab_pmr::nxdn::{CacMsg, Rfct, Lich, Steal, sim};

    /// A Type C control channel: an SRV_INFO beacon (global location id),
    /// a SITE_INFO with the direct-frequency-assignment band plan, then a
    /// group voice grant on another OFN.
    fn control_channel() -> Vec<u8> {
        let lich = Lich::new(Rfct::Rcch, 0, Steal::Both, true);
        let loc = (0x2A1u32 << 12) | 5;
        let mut srv = CacMsg::default();
        srv.put(2, 6, 0x19);
        srv.put(8, 24, loc);
        srv.put(32, 16, 0x0301);
        let mut site = CacMsg::default();
        site.put(2, 6, 0x18);
        site.put(8, 24, loc);
        // CA_INFO: RCN 1 (DFA), base 400 MHz, step 3.125 kHz.
        site.put(88, 24, (1 << 23) | (3 << 21) | (3 << 18));
        let mut assgn = CacMsg::default();
        assgn.put(2, 6, 0x04);
        assgn.put(8, 8, 0); // no emergency
        assgn.put(16, 3, 1); // group call
        assgn.put(24, 16, 7001);
        assgn.put(40, 16, 105);
        assgn.put(64, 16, 4016); // OFN → 400 MHz + 4016 × 3.125 kHz
        let mut bits = Vec::new();
        for m in [&srv; 4] {
            bits.extend(sim::frame_cac(lich, 3, m));
        }
        // A grant before any SITE_INFO: a channel number with no band plan
        // to resolve it (the trunk store's band plan does, or not).
        let mut chansgn = CacMsg::default();
        chansgn.put(2, 6, 0x04);
        chansgn.put(16, 3, 1);
        chansgn.put(24, 16, 7002);
        chansgn.put(40, 16, 106);
        chansgn.put(62, 10, 123);
        bits.extend(sim::frame_cac(lich, 3, &chansgn));
        bits.extend(sim::frame_cac(lich, 3, &site));
        for _ in 0..4 {
            bits.extend(sim::frame_cac(lich, 3, &assgn));
        }
        bits
    }

    #[test]
    fn decodes_a_type_c_control_channel() {
        let mut iq = sim::modulate(&control_channel(), RATE, 0.1);
        sim::add_noise(&mut iq, RATE, 20.0, 300.0, 9);
        let mut d = Factory(Mode::Nxdn48).create();
        let (mut log, mut grants, mut status, mut sites, mut signals) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let tuning = Tuning {
            center_hz: 462_037_500.0,
            sample_rate: RATE,
            generation: 0,
        };
        for (n, chunk) in iq.chunks(2_400).enumerate() {
            let block = Block {
                iq: chunk,
                tuning,
                first_sample: n as u64 * 2_400,
                dropped_before: 0,
                live: false,
            };
            let mut sink = Sink::default();
            d.process(&block, &mut sink);
            log.append(&mut sink.log);
            grants.append(&mut sink.trunk.grants);
            sites.append(&mut sink.trunk.sites);
            signals.append(&mut sink.trunk.signals);
            if let Some(s) = sink.trunk.status.take() {
                status.push(s);
            }
        }
        // The system and site come out of the SRV_INFO location id.
        let st = status
            .iter()
            .find(|s| s.locked && s.identity.protocol == TrunkProtocol::Nxdn)
            .expect("a locked trunk status");
        assert_eq!(st.identity.system_id, Some(673));
        assert_eq!(st.identity.site, Some(5));
        assert_eq!(st.control_hz, 462_037_500.0);
        // The grant, with its OFN turned into Hz by the band plan.
        let g = grants
            .iter()
            .find(|g| g.source == Some(7001))
            .expect("the DFA grant");
        assert_eq!(g.group, Some(105));
        assert_eq!(g.source, Some(7001));
        assert_eq!(
            g.channel.hz,
            Some(400_000_000.0 + 4016.0 * 3125.0),
            "{grants:?}"
        );
        // A channel-number grant keeps its raw number for the trunk
        // store's band plan.
        let cg = grants
            .iter()
            .find(|g| g.source == Some(7002))
            .expect("the channel-number grant");
        assert_eq!(cg.channel.lpcn, Some(123));
        assert_eq!(cg.channel.hz, None);
        // Everything is in the signalling log, deduplicated.
        assert!(
            signals
                .iter()
                .any(|s| s.text.contains("SRV_INFO global system 673 site 5")),
            "{signals:#?}"
        );
        assert!(
            signals.iter().any(|s| s.text.contains("band plan 1/3/3")),
            "{signals:#?}"
        );
        assert!(
            log.iter()
                .any(|l| l.starts_with("control channel: grant TG 105 → 7001")),
            "{log:#?}"
        );
    }

    #[test]
    fn logs_a_call_and_speaks() {
        let msg = Message::vcall(0x01, 1234, 77, true);
        let (bits, frames) = sim::call(5, &msg, 2);
        let mut iq = sim::modulate(&bits, RATE, 0.1);
        sim::add_noise(&mut iq, RATE, 20.0, 200.0, 4);
        let mut d = Factory(Mode::Nxdn48).create();
        let (mut log, mut sound, mut card) = (Vec::new(), 0usize, None);
        let tuning = Tuning {
            center_hz: 0.0,
            sample_rate: RATE,
            generation: 0,
        };
        for (n, chunk) in iq.chunks(2_400).enumerate() {
            let block = Block {
                iq: chunk,
                tuning,
                first_sample: n as u64 * 2_400,
                dropped_before: 0,
                live: false,
            };
            let mut sink = Sink::default();
            d.process(&block, &mut sink);
            log.append(&mut sink.log);
            card = sink.card.or(card);
            sound += sink.audio.iter().map(|a| a.samples.len()).sum::<usize>();
        }
        assert!(
            log.iter().any(|l| l == "group call TG 77 from 1234"),
            "{log:#?}"
        );
        assert!(
            log.iter()
                .any(|l| l.starts_with("end of group call TG 77 from 1234")
                    && l.contains(&format!("{frames} voice frames"))),
            "{log:#?}"
        );
        assert_eq!(sound, frames as usize * 960);
        assert!(card.is_some());
    }
}
