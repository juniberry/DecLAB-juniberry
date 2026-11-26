// made by CasualArclamp
//! P25 phase 2, from `crates/declab-pmr`: a TDMA traffic channel's two
//! slots — calls (who, to which talkgroup, how long, the voice BER) from
//! the MAC's PTT and channel-user messages, encryption from MAC_PTT and the
//! ESS, voice through the AMBE+2 vocoder at 48 kHz.
//!
//! The scrambling is found from the channel itself (the seed's WACN,
//! system and NAC are shown once it is); until then voice is counted, not
//! played. The seed can also be given: `p25p2_seed` = `WACN-SYSTEM-NAC` in
//! hex, as the phase 1 control channel's network status shows them.
//!
//! Sound: one slot at a time, the first to carry voice, held until its call
//! has been quiet a second (as DMR's two slots). Encrypted calls are logged
//! but not played.

use std::collections::{HashMap, VecDeque};

use crate::heard::HeardList;
use declab_api::{
    Audio, Block, Card, Decoder, DecoderFactory, DecoderInfo, Family, Gauge, GrantKind, InputSpec,
    Iq, Lock, Sink, TrunkAlias, TrunkChannel, TrunkGrant, TrunkIdentity, TrunkProtocol, TrunkSignal, TrunkStatus,
};
use declab_pmr::dmr::ambe::AmbeFrame;
use declab_pmr::p25::{Band, Tsbk, alias};
use declab_pmr::p25p2::receiver::{RATE, SNR_GATE_DB};
use declab_pmr::p25p2::{Event, MacMsg, MacOp, MacPdu, Receiver, scramble};
use declab_pmr::vocoder::ambe2::{self, Ambe2Decoder, FrameKind};
use declab_pmr::vocoder::Upsample6;

const RECENT: usize = 8;
const SYMBOL_POINTS: usize = 400;
/// A call with no voice or signalling for this long has ended.
const CALL_TIMEOUT_S: f64 = 1.5;
/// Silence after which the slot being played lets go of the speaker.
const PLAY_HOLD_S: f64 = 1.0;

pub struct Factory;

impl DecoderFactory for Factory {
    fn info(&self) -> DecoderInfo {
        DecoderInfo {
            id: "p25p2",
            name: "P25 phase 2",
            family: Family::Voice,
            standard: "TIA-102.BBAB/BBAC (layouts after OP25 and DSD-FME)",
            summary: "P25 phase 2 TDMA traffic channel: both slots, AMBE+2 speech",
        }
    }

    fn input(&self, _source_rate: f64) -> InputSpec {
        InputSpec {
            sample_rate: Some(RATE),
            bandwidth_hz: 12_500.0,
            block_len: 2_400,
        }
    }

    fn create(&self) -> Box<dyn Decoder> {
        Box::new(P25p2::new())
    }

    fn default_scope(&self) -> &'static str {
        "Symbols"
    }
}

/// Phase 2's SNR gate for the settings panel, with its measured figures
/// (`p25p2_sweep`).
#[cfg(feature = "ui")]
pub(crate) fn gate() -> crate::gate_panel::Gate {
    crate::gate_panel::Gate {
        label: "P25 phase 2",
        key: "snr_gate",
        db: SNR_GATE_DB,
        noise_max: 5.1,
        real_median: 15.0,
    }
}

fn slot_name(ch: u8) -> &'static str {
    if ch == 0 { "TS1" } else { "TS2" }
}

#[derive(Clone)]
struct Call {
    source: u32,
    dest: u32,
    group: bool,
    encrypted: bool,
    start_s: f64,
    last_s: f64,
    frames: u64,
    errors: u64,
}

impl Call {
    fn name(&self) -> String {
        if self.group { format!("TG {}", self.dest) } else { format!("private {}", self.dest) }
    }

    fn describe(&self) -> String {
        if self.group {
            format!("group call TG {} from {}", self.dest, self.source)
        } else {
            format!("private call {} → {}", self.source, self.dest)
        }
    }

    fn short(&self) -> String {
        let lock = if self.encrypted { " 🔒" } else { "" };
        if self.group {
            format!("TG {} ← {}{lock}", self.dest, self.source)
        } else {
            format!("{} → {}{lock}", self.source, self.dest)
        }
    }
}

struct P25p2 {
    rx: Receiver,
    events: Vec<Event>,
    calls: [Option<Call>; 2],
    /// The last non-call MAC messages logged, so repeats are logged once.
    last_msgs: Vec<MacMsg>,
    recent: VecDeque<(String, String)>,
    heard: HeardList,
    now_s: f64,
    since_report: usize,
    sym_hist: VecDeque<f32>,
    vocoders: [Ambe2Decoder; 2],
    up: Upsample6,
    playing: Option<(u8, f64)>,
    frames_out: u64,
    pcm8: Vec<f32>,
    pcm48: Vec<f32>,
    /// Channel identifier bands the LCCH's IDEN updates have given, by
    /// their 4-bit id: what turns a grant's band+channel into a frequency.
    bands: HashMap<u8, Band>,
    /// The system identity, as the LCCH's TSBKs have revealed it.
    wacn: Option<u32>,
    system_id: Option<u16>,
    rfss: Option<u8>,
    site: Option<u8>,
    /// The colour code (NAC) the LCCH's signal carries, if any has arrived.
    nac: Option<u16>,
    /// The channel's RF frequency (the block's 0 Hz), Hz.
    control_hz: f64,
    /// The last status sent, to avoid repeating it.
    last_status: Option<TrunkStatus>,
    /// The last non-grant TSBKs logged, so repeats are logged once.
    last_tsbk: Vec<Tsbk>,
    /// The system text logged (RFSS status), so it is logged once.
    system_text: Option<String>,
    /// The control channel's own band and channel number (from
    /// NET_STATUS/RFSS_STATUS), for the device's frequency error (see the
    /// phase 1 adapter's `control_channel`).
    control_channel: Option<(u8, u16)>,
    /// The correction last reported, so it is logged once.
    logged_correction: Option<f64>,
    /// Motorola talker aliases: the FACCH-S carrier and the LCCH's
    /// vendor TSBK carrier.
    facch_alias: alias::FacchAssembler,
    tsbk_alias: alias::TsbkAssembler,
}

impl P25p2 {
    fn new() -> Self {
        let mut rx = Receiver::new();
        rx.enable_tap(true);
        P25p2 {
            rx,
            events: Vec::new(),
            calls: [None, None],
            last_msgs: Vec::new(),
            recent: VecDeque::new(),
            heard: HeardList::default(),
            now_s: 0.0,
            since_report: 0,
            sym_hist: VecDeque::new(),
            vocoders: [Ambe2Decoder::new(), Ambe2Decoder::new()],
            up: Upsample6::new(),
            playing: None,
            frames_out: 0,
            pcm8: Vec::with_capacity(4 * ambe2::FRAME),
            pcm48: Vec::with_capacity(24 * ambe2::FRAME),
            bands: HashMap::new(),
            wacn: None,
            system_id: None,
            rfss: None,
            site: None,
            nac: None,
            control_hz: 0.0,
            last_status: None,
            last_tsbk: Vec::new(),
            system_text: None,
            control_channel: None,
            logged_correction: None,
            facch_alias: alias::FacchAssembler::default(),
            tsbk_alias: alias::TsbkAssembler::default(),
        }
    }

    fn note(&mut self, label: String, value: String, out: &mut Sink) {
        out.log(format!("{label}: {value}"));
        self.recent.push_front((label, value));
        self.recent.truncate(RECENT);
    }

    /// A call named on slot `ch`: a new one starts (ending what was there)
    /// unless it is the call already in progress.
    fn start_call(&mut self, ch: u8, source: u32, dest: u32, group: bool, encrypted: bool, out: &mut Sink) {
        let c = ch as usize;
        if let Some(cur) = &mut self.calls[c]
            && cur.dest == dest
            && cur.group == group
            && (cur.source == source || source == 0)
        {
            cur.last_s = self.now_s;
            cur.encrypted |= encrypted;
            return;
        }
        self.end_call(ch, out);
        let call = Call {
            source,
            dest,
            group,
            encrypted,
            start_s: self.now_s,
            last_s: self.now_s,
            frames: 0,
            errors: 0,
        };
        let tag = if encrypted { " (encrypted)" } else { "" };
        self.note(slot_name(ch).into(), format!("{}{tag}", call.describe()), out);
        self.heard
            .start(self.now_s, &call.name(), slot_name(ch), Some(&source.to_string()), encrypted);
        self.calls[c] = Some(call);
    }

    fn end_call(&mut self, ch: u8, out: &mut Sink) {
        if self.playing.is_some_and(|(p, _)| p == ch) {
            self.playing = None;
        }
        if let Some(c) = self.calls[ch as usize].take() {
            self.heard.end(&c.name());
            let ber = 100.0 * c.errors as f64 / (c.frames * 46).max(1) as f64;
            out.log(format!(
                "{}: end of {} after {:.1} s, {} voice frames, BER {ber:.2} %",
                slot_name(ch),
                c.describe(),
                c.last_s - c.start_s,
                c.frames
            ));
        }
    }

    fn mac(&mut self, ch: u8, pdu: MacPdu, out: &mut Sink) {
        // The Motorola talker alias rides FACCH-S vendor PDUs; the
        // assembler returns (alias, talkgroup) when complete.
        for m in &pdu.messages {
            if let MacMsg::Other { op: 0x91 | 0x95, bytes } = m
                && let Some((a, _tg)) = self.facch_alias.add(bytes, self.now_s)
            {
                self.alias(a, out);
            }
        }
        match pdu.op {
            MacOp::Ptt => {
                if let Some((src, grp, alg, _)) = pdu.ptt {
                    self.start_call(ch, src, u32::from(grp), true, alg != 0x80, out);
                }
            }
            MacOp::EndPtt => self.end_call(ch, out),
            MacOp::Idle => self.end_call(ch, out),
            _ => {}
        }
        for m in pdu.messages {
            match m {
                MacMsg::GroupVoice { opts, group, source } => {
                    if pdu.op != MacOp::Idle {
                        self.start_call(ch, source, u32::from(group), true, opts & 0x40 != 0, out);
                    }
                }
                MacMsg::UnitVoice { opts, target, source } => {
                    if pdu.op != MacOp::Idle {
                        self.start_call(ch, source, target, false, opts & 0x40 != 0, out);
                    }
                }
                m => {
                    if self.last_msgs.contains(&m) {
                        continue;
                    }
                    self.last_msgs.push(m.clone());
                    if self.last_msgs.len() > 32 {
                        self.last_msgs.remove(0);
                    }
                    self.note(slot_name(ch).into(), m.to_string(), out);
                }
            }
        }
    }

    /// An OTA radio name, once its alias has reassembled.
    fn alias(&mut self, a: alias::Alias, out: &mut Sink) {
        self.note("alias".into(), format!("{} is “{}”", a.radio_id, a.name), out);
        out.trunk.aliases.push(TrunkAlias {
            identity: self.identity(),
            is_group: false,
            id: a.radio_id,
            name: a.name,
            at_s: self.now_s,
        });
    }

    fn voice(&mut self, ch: u8, frames: &[AmbeFrame], out: &mut Sink) {
        let c = ch as usize;
        let encrypted = self.calls[c].as_ref().is_some_and(|x| x.encrypted);
        if let Some(call) = &mut self.calls[c] {
            call.frames += frames.len() as u64;
            call.errors += frames.iter().map(|f| u64::from(f.errors)).sum::<u64>();
            call.last_s = self.now_s;
            let (name, src) = (call.name(), call.source.to_string());
            self.heard
                .talk(self.now_s, &name, slot_name(ch), Some(&src), encrypted, 0.02 * frames.len() as f64);
        }
        match self.playing {
            Some((p, t)) if p != ch && self.now_s - t < PLAY_HOLD_S => return,
            Some((p, _)) if p == ch => {}
            _ => {
                self.vocoders[c].reset();
                self.up.reset();
            }
        }
        if encrypted {
            return;
        }
        self.playing = Some((ch, self.now_s));
        self.pcm8.clear();
        let mut buf = [0f32; ambe2::FRAME];
        for f in frames {
            if self.vocoders[c].decode(&f.bits, f.data_errors, &mut buf) != FrameKind::Erasure {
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

    /// The system identity as it stands. The store crate fills the stable
    /// key; here only the fields the LCCH has revealed.
    fn identity(&self) -> TrunkIdentity {
        TrunkIdentity {
            protocol: TrunkProtocol::P25,
            wacn: self.wacn,
            system_id: self.system_id,
            rfss: self.rfss,
            site: self.site,
            nac: self.nac,
            control_hz: self.control_hz,
            ..TrunkIdentity::default()
        }
    }

    /// A grant's channel as text, with its frequency once its band is known.
    fn channel(&self, band: u8, ch: u16) -> String {
        match self.bands.get(&band) {
            Some(b) => format!("{:.5} MHz", b.downlink_hz(ch) / 1e6),
            None => format!("{band}-{ch}"),
        }
    }

    /// The device's frequency error, as the phase 1 adapter measures it
    /// (see `control_channel`), so the LCCH-resolved grants land on the
    /// carriers where they actually are.
    fn freq_correction(&self) -> Option<f64> {
        let (band, ch) = self.control_channel?;
        let plan = self.bands.get(&band)?.downlink_hz(ch);
        let measured = self.control_hz + self.rx.stats.offset_hz as f64;
        let c = measured - plan;
        (c.abs() < 20_000.0).then_some(c)
    }

    /// A grant as a trunk event, for the store: followers are seeded from
    /// these (the phase 2 traffic channel decodes voice, and the seed for
    /// its scrambling comes from the control channel's identity).
    fn trunk_grant(
        &self,
        kind: GrantKind,
        band: u8,
        channel: u16,
        group: Option<u32>,
        source: Option<u32>,
        target: Option<u32>,
        encrypted: bool,
        emergency: bool,
        out: &mut Sink,
    ) {
        let hz = self.bands.get(&band).map(|b| b.downlink_hz(channel) + self.freq_correction().unwrap_or(0.0));
        out.trunk.grants.push(TrunkGrant {
            identity: self.identity(),
            kind,
            group,
            source,
            target,
            channel: TrunkChannel {
                hz,
                raw: self.channel(band, channel),
                slot: None,
                lpcn: None,
                same_carrier: false,
            },
            encrypted,
            emergency,
            priority: None,
            call: None,
            at_s: self.now_s,
        });
    }

    /// An LCCH PDU: its MAC messages, whose abbreviated form (the top bits
    /// 01, as OP25's `convert_abbrev_msg`) carries the phase 1 TSBKs a
    /// phase 2 control channel sends.
    fn lcch(&mut self, nac: u16, pdu: MacPdu, out: &mut Sink) {
        self.nac = Some(nac);
        for m in pdu.messages {
            match m {
                MacMsg::Other { op, ref bytes } if op >> 6 == 1 && bytes.len() >= 9 => {
                    // Abbreviated message → TSBK: the opcode with the LB bit
                    // set, no manufacturer, the message's eight data bytes.
                    let mut word = [0u8; 10];
                    word[0] = 0x80 | (op & 0x3f);
                    word[2..10].copy_from_slice(&bytes[1..9]);
                    let t = Tsbk::parse(&word);
                    self.tsbk(t, out);
                }
                m => {
                    if self.last_msgs.contains(&m) {
                        continue;
                    }
                    self.last_msgs.push(m.clone());
                    if self.last_msgs.len() > 32 {
                        self.last_msgs.remove(0);
                    }
                    self.note("CC".into(), m.to_string(), out);
                }
            }
        }
    }

    /// A TSBK that arrived inside an LCCH: the same handling as the phase 1
    /// control channel's — bands, grants, the system identity (whose WACN
    /// and system also seed this system's traffic channels' scrambling).
    fn tsbk(&mut self, t: Tsbk, out: &mut Sink) {
        if let Tsbk::Iden { id, band } = t {
            self.bands.insert(id, band);
        }
        out.trunk.signals.push(TrunkSignal {
            identity: self.identity(),
            at_s: self.now_s,
            text: t.to_string(),
            raw: Vec::new(),
        });
        match t {
            Tsbk::VendorAlias { source, index, count, data, .. } => {
                if let Some(a) = self.tsbk_alias.add(source, index, count, data, self.now_s) {
                    self.alias(a, out);
                }
                return;
            }
            Tsbk::GroupGrant { opts, band, channel, group, source } => {
                self.trunk_grant(
                    GrantKind::GroupVoice,
                    band,
                    channel,
                    Some(u32::from(group)),
                    Some(source),
                    None,
                    opts.encrypted(),
                    opts.emergency(),
                    out,
                );
                self.note("CC".into(), format!("grant TG {group} ← {source} on {}", self.channel(band, channel)), out);
            }
            Tsbk::UnitGrant { band, channel, target, source } => {
                self.trunk_grant(
                    GrantKind::PrivateVoice,
                    band,
                    channel,
                    None,
                    Some(source),
                    Some(target),
                    false,
                    false,
                    out,
                );
                self.note("CC".into(), format!("grant {source} → {target} on {}", self.channel(band, channel)), out);
            }
            Tsbk::GroupGrantUpdate { a, b } => {
                for (band, ch, group) in std::iter::once(a).chain(b) {
                    self.trunk_grant(
                        GrantKind::GroupVoice,
                        band,
                        ch,
                        Some(u32::from(group)),
                        None,
                        None,
                        false,
                        false,
                        out,
                    );
                }
                let mut s = format!("TG {} on {}", a.2, self.channel(a.0, a.1));
                if let Some(b) = b {
                    s += &format!(", TG {} on {}", b.2, self.channel(b.0, b.1));
                }
                self.note("CC".into(), format!("grant update {s}"), out);
            }
            Tsbk::NetStatus { wacn, system, band, channel } => {
                self.wacn = Some(wacn);
                self.system_id = Some(system);
                self.control_channel = Some((band, channel));
                // Phase 2 traffic channels are scrambled with WACN, system
                // and the NAC: hand the seed to every receiver in the
                // process, as the phase 1 control channel does.
                if let Some(nac) = self.nac {
                    declab_pmr::p25p2::receiver::remember_seed(scramble::seed(wacn, system, nac));
                }
            }
            Tsbk::RfssStatus { system, rfss, site, band, channel } => {
                self.system_id = Some(system);
                self.rfss = Some(rfss);
                self.site = Some(site);
                self.control_channel = Some((band, channel));
            }
            _ => {}
        }
        let text = match t {
            Tsbk::RfssStatus { system, rfss, site, band, channel } => {
                let sys = format!(
                    "system {system:03X} RFSS {rfss} site {site}, control channel {}",
                    self.channel(band, channel)
                );
                if self.system_text.as_deref() != Some(&sys) {
                    out.log(format!("system: {sys}"));
                    self.system_text = Some(sys);
                }
                return;
            }
            t => t.to_string(),
        };
        let grant = matches!(t, Tsbk::GroupGrant { .. } | Tsbk::UnitGrant { .. });
        if !grant {
            if self.last_tsbk.contains(&t) {
                return;
            }
            let same = |a: &Tsbk| std::mem::discriminant(a) == std::mem::discriminant(&t);
            self.last_tsbk.retain(|a| !same(a));
            self.last_tsbk.push(t);
        }
        self.note("CC".into(), text, out);
    }

    fn take_events(&mut self, out: &mut Sink) {
        for e in std::mem::take(&mut self.events) {
            match e {
                Event::Mac { ch, pdu, .. } => self.mac(ch, pdu, out),
                Event::Voice { ch, frames } => self.voice(ch, &frames, out),
                Event::Encryption { ch, algid, .. } => {
                    if let Some(c) = &mut self.calls[ch as usize]
                        && algid != 0x80
                        && !c.encrypted
                    {
                        c.encrypted = true;
                        out.log(format!("{}: encrypted (ALGID 0x{algid:02X})", slot_name(ch)));
                    }
                }
                Event::Scrambling { wacn, system, nac } => out.log(format!(
                    "scrambling found: WACN {wacn:05X}, system {system:03X}, NAC {nac:03X}"
                )),
                Event::Lcch { nac, pdu } => self.lcch(nac, pdu, out),
            }
        }
        for ch in 0..2u8 {
            if self.calls[ch as usize]
                .as_ref()
                .is_some_and(|c| self.now_s - c.last_s > CALL_TIMEOUT_S)
            {
                self.end_call(ch, out);
            }
        }
    }

    fn report(&mut self, out: &mut Sink) {
        let st = self.rx.stats.clone();
        let calling = self.calls.iter().any(Option::is_some);
        out.lock = match (st.locked, calling) {
            (false, _) => Lock::Searching,
            (true, true) => Lock::Locked,
            (true, false) => Lock::Synced,
        };
        // A control channel's status, sent only while it is locked (or when
        // it just unlocked): an unlocked mode must not mint a system from
        // the channel frequency alone.
        let cc = st.locked && st.lcch > 0;
        let had = self.last_status.as_ref().is_some_and(|s| s.locked);
        if cc || had {
            let status = TrunkStatus {
                identity: self.identity(),
                locked: cc,
                control_hz: self.control_hz,
                since_s: self.now_s,
                quality: Some(st.sync_quality.clamp(0.0, 1.0)),
                control_frames: st.timeslots,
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
        let headline = if calling {
            self.calls
                .iter()
                .enumerate()
                .filter_map(|(i, c)| c.as_ref().map(|c| format!("{} {}", slot_name(i as u8), c.short())))
                .collect::<Vec<_>>()
                .join(" · ")
        } else if st.locked && st.lcch > 0 {
            "P25 phase 2 control channel".into()
        } else if st.locked && st.acch_ok == 0 {
            "TDMA traffic channel".into()
        } else if st.locked {
            "traffic channel".into()
        } else {
            "searching".into()
        };
        let pair = |k: &str, v: String| (k.to_string(), v);
        let scrambling = match st.scrambling {
            Some((w, s, n)) => format!("WACN {w:05X}, system {s:03X}, NAC {n:03X}"),
            None if st.voice_held > 0 => format!("not found yet ({} voice bursts held)", st.voice_held),
            None => "not found yet".into(),
        };
        out.card = Some(Card {
            title: "P25 phase 2".into(),
            headline,
            gauge: st.locked.then(|| Gauge {
                label: "eye SNR".into(),
                value_db: st.eye_snr_db,
                need_db: Some(8.0),
                need_label: "voice".into(),
                range: (0.0, 30.0),
            }),
            details: vec![
                pair("system", scrambling),
                pair("offset", format!("{:+.0} Hz", st.offset_hz)),
                pair("voice frames", format!("{} (BER {ber:.2} %)", st.voice_frames)),
                pair(
                    "timeslots",
                    format!("{} ({} unreadable, {} CRC fails)", st.timeslots, st.bursts_bad, st.crc_fail),
                ),
                pair(
                    "sync",
                    format!("{:.2} ({:.0} dB)", st.sync_quality, st.sync_snr_db.max(-99.0)),
                ),
                pair("SNR gate", format!("{:.0} dB ({} turned away)", self.rx.snr_gate_db, st.gated)),
                pair("spoken", format!("{} frames", self.frames_out)),
                pair("LCCH", format!("{} ({} good)", st.lcch, st.lcch_ok)),
            ],
            text: self.recent.iter().cloned().collect(),
        });
    }
}

/// `WACN-SYSTEM-NAC` in hex → the packed seed.
fn parse_seed(s: &str) -> Option<u64> {
    let p: Vec<&str> = s.trim().split(['-', ':', ' ', '.']).filter(|x| !x.is_empty()).collect();
    let [w, sy, n] = p.as_slice() else { return None };
    let h = |x: &str| u32::from_str_radix(x.trim_start_matches("0x"), 16).ok();
    Some(scramble::seed(h(w)?, h(sy)? as u16, h(n)? as u16))
}

impl Decoder for P25p2 {
    fn command(&mut self, cmd: declab_api::Command, out: &mut Sink) {
        if let declab_api::Command::Set { key, value } = cmd {
            match key.as_str() {
                "snr_gate" => match value.parse::<f32>() {
                    Ok(db) => self.rx.snr_gate_db = db.clamp(0.0, 20.0),
                    Err(_) => out.log(format!("p25p2: bad gate {value:?}")),
                },
                "p25p2_seed" => match parse_seed(&value) {
                    Some(s) => self.rx.set_seed(s),
                    None => out.log(format!("p25p2: seed {value:?} is not WACN-SYSTEM-NAC in hex")),
                },
                _ => out.log(format!("p25p2: no setting {key:?}")),
            }
        }
    }

    fn process(&mut self, block: &Block<'_>, out: &mut Sink) {
        self.rx.process(block.iq, &mut self.events);
        self.now_s = (block.first_sample + block.iq.len() as u64) as f64 / block.tuning.sample_rate;
        self.control_hz = block.tuning.center_hz;
        if let Some(c) = self.freq_correction()
            && self.logged_correction != Some(c)
            && c.abs() > 500.0
        {
            self.note(
                "CC".into(),
                format!(
                    "frequency error {c:+.0} Hz (control channel measured off its band-plan spot), grants corrected"
                ),
                out,
            );
            self.logged_correction = Some(c);
        }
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
        self.calls = [None, None];
        self.playing = None;
        self.sym_hist.clear();
        self.bands.clear();
        self.wacn = None;
        self.system_id = None;
        self.rfss = None;
        self.site = None;
        self.nac = None;
        self.last_status = None;
        self.last_tsbk.clear();
        self.system_text = None;
        self.control_channel = None;
        self.logged_correction = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use declab_api::Tuning;
    use declab_pmr::p25p2::sim::{self, Call as SimCall};

    #[test]
    fn logs_both_slots_and_plays_one() {
        let seed = scramble::seed(0xBEE00, 0x3A1, 0x293);
        let calls = [
            Some(SimCall { group: 4001, source: 1_234_567, algid: 0x80 }),
            Some(SimCall { group: 77, source: 7_654_321, algid: 0x84 }),
        ];
        let (dibits, frames) = sim::channel(seed, calls, 6);
        let mut iq = sim::modulate(&dibits, RATE, 0.1);
        sim::add_noise(&mut iq, RATE, 20.0, -200.0, 5);
        let mut d = Factory.create();
        let tuning = Tuning { center_hz: 0.0, sample_rate: RATE, generation: 0 };
        let (mut log, mut sound) = (Vec::new(), 0usize);
        for (n, chunk) in iq.chunks(2_400).enumerate() {
            let mut sink = Sink::default();
            let block = Block { iq: chunk, tuning, first_sample: n as u64 * 2_400, dropped_before: 0, live: false };
            d.process(&block, &mut sink);
            log.append(&mut sink.log);
            sound += sink.audio.iter().map(|a| a.samples.len()).sum::<usize>();
        }
        assert!(log.iter().any(|l| l == "scrambling found: WACN BEE00, system 3A1, NAC 293"), "{log:#?}");
        assert!(log.iter().any(|l| l == "TS1: group call TG 4001 from 1234567"), "{log:#?}");
        assert!(log.iter().any(|l| l == "TS2: group call TG 77 from 7654321 (encrypted)"), "{log:#?}");
        assert!(log.iter().any(|l| l.starts_with("TS1: end of group call TG 4001")), "{log:#?}");
        // TS1's voice only (TS2 is encrypted): half the frames, 20 ms each.
        assert_eq!(sound, frames as usize / 2 * 960, "{log:#?}");
    }

    #[test]
    fn seeds_parse() {
        assert_eq!(parse_seed("BEE00-3A1-293"), Some(scramble::seed(0xBEE00, 0x3A1, 0x293)));
        assert_eq!(parse_seed("nope"), None);
    }

    /// An abbreviated LCCH message from a TSBK: the opcode's low six bits
    /// with the top bits 01, then the TSBK's eight data bytes.
    fn abbrev(t: &Tsbk) -> MacMsg {
        let b = t.to_bytes();
        let mut m = vec![0x40 | (b[0] & 0x3f)];
        m.extend_from_slice(&b[2..10]);
        MacMsg::Other { op: m[0], bytes: m }
    }

    #[test]
    fn reads_a_phase_2_control_channel() {
        use declab_api::Tuning;
        use declab_pmr::p25p2::sim::{self, Burst};
        let iden = Tsbk::Iden {
            id: 1,
            band: Band { base_hz: 851_006_250.0, spacing_hz: 6250.0, slots: 2 },
        };
        let net = Tsbk::NetStatus { wacn: 0xBEE00, system: 0x3A1, band: 1, channel: 0 };
        let rfss = Tsbk::RfssStatus { system: 0x3A1, rfss: 2, site: 3, band: 1, channel: 0 };
        let grant = Tsbk::GroupGrant {
            opts: declab_pmr::p25::ServiceOptions(0),
            band: 1,
            channel: 0x10,
            group: 101,
            source: 77,
        };
        let (net, rfss, iden, grant) = (net, rfss, iden, grant);
        let mut site = sim::Site::new(0);
        for _ in 0..3 {
            for pdu in [&net, &rfss, &iden, &grant] {
                let pdu = MacPdu {
                    op: MacOp::Signal,
                    ptt: None,
                    messages: vec![abbrev(pdu)],
                };
                for _ in 0..3 {
                    site.push(&Burst::Lcch(pdu.clone(), 0x293));
                }
            }
        }
        let mut iq = sim::modulate(&site.dibits, RATE, 0.1);
        sim::add_noise(&mut iq, RATE, 20.0, -200.0, 5);
        let mut d = Factory.create();
        let tuning = Tuning { center_hz: 851_406_250.0, sample_rate: RATE, generation: 0 };
        let (mut log, mut grants, mut signals) = (Vec::new(), Vec::new(), Vec::new());
        let mut status = Vec::new();
        for (n, chunk) in iq.chunks(2_400).enumerate() {
            let mut sink = Sink::default();
            let block = Block { iq: chunk, tuning, first_sample: n as u64 * 2_400, dropped_before: 0, live: false };
            d.process(&block, &mut sink);
            log.append(&mut sink.log);
            grants.append(&mut sink.trunk.grants);
            signals.append(&mut sink.trunk.signals);
            status.extend(sink.trunk.status);
        }
        assert!(
            grants.iter().any(|g| g.group == Some(101) && g.source == Some(77) && g.channel.hz.is_some()),
            "{grants:#?}"
        );
        assert!(
            status.iter().any(|s| s.locked && s.identity.wacn == Some(0xBEE00) && s.identity.nac == Some(0x293)),
            "{status:#?}"
        );
        assert!(log.iter().any(|l| l.contains("system 3A1 RFSS 2 site 3")), "{log:#?}");
        assert!(log.iter().any(|l| l.contains("grant TG 101 ← 77")), "{log:#?}");
        assert!(!signals.is_empty());
    }
}
