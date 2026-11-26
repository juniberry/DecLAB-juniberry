// made by CasualArclamp
//! The trunk store: aggregates [`declab_api::TrunkReport`]s into per-system
//! records.
//!
//! The GUI owns one store and feeds it every report drained from the host.
//! The store is deliberately protocol-agnostic: it only needs the identity
//! and the identifiers a report carries, so P25, DMR, NXDN and TETRA land in
//! the same tables. Rule evaluation and follow decisions come later
//! (`crate::rules`); this module only keeps the facts straight.

use std::collections::{BTreeMap, BTreeSet};

use declab_api::{
    GrantKind, TrunkAlias, TrunkChannelFreq, TrunkGrant, TrunkIdentity, TrunkReport, TrunkSignal,
    TrunkStatus,
};

use crate::key::system_key;
use crate::model::{CallEntry, SignalEntry, SystemKey, SystemRecord};

/// Grants kept in the session call log.
const HISTORY_MAX: usize = 2000;
/// Control-channel messages kept in the session signalling log.
const SIGNAL_MAX: usize = 5000;

/// The running store: one [`SystemRecord`] per system key.
#[derive(Default)]
pub struct TrunkStore {
    pub systems: BTreeMap<SystemKey, SystemRecord>,
    /// The session's call log, oldest first.
    pub history: Vec<CallEntry>,
    /// The session's signalling log, oldest first.
    pub signals: Vec<SignalEntry>,
    /// The last grant folded in, to skip the control channel's steady repeats.
    last_call: Option<(SystemKey, Option<u32>, Option<u32>, String, f64)>,
}

/// Copy the identity fields into a system record, preferring the first value
/// seen for each field.
fn update_identity(sys: &mut SystemRecord, id: &TrunkIdentity) {
    sys.protocol = id.protocol;
    if !id.system_name.is_empty() {
        sys.system_name = id.system_name.clone();
    }
    if !id.site_name.is_empty() {
        sys.site_name = id.site_name.clone();
    }
    sys.wacn = id.wacn.or(sys.wacn);
    sys.system_id = id.system_id.or(sys.system_id);
    sys.rfss = id.rfss.or(sys.rfss);
    sys.site = id.site.or(sys.site);
    sys.nac = id.nac.or(sys.nac);
    sys.color_code = id.color_code.or(sys.color_code);
    sys.mcc = id.mcc.or(sys.mcc);
    sys.mnc = id.mnc.or(sys.mnc);
    sys.location_area = id.location_area.or(sys.location_area);
    if id.control_hz != 0.0 {
        sys.control_hz = id.control_hz;
    }
}

impl TrunkStore {
    /// Fold one report into the store. Returns the keys of the systems the
    /// report touched, so the UI can highlight them.
    pub fn apply(&mut self, report: &TrunkReport) -> BTreeSet<SystemKey> {
        let mut touched = BTreeSet::new();
        if let Some(status) = &report.status {
            self.apply_status(status);
            touched.insert(system_key(&status.identity));
        }
        for g in &report.grants {
            self.apply_grant(g);
            self.note_call(g);
            touched.insert(system_key(&g.identity));
        }
        for a in &report.aliases {
            self.apply_alias(a);
            touched.insert(system_key(&a.identity));
        }
        for c in &report.channel_freqs {
            self.apply_channel_freq(c);
            touched.insert(system_key(&c.identity));
        }
        for s in &report.signals {
            self.note_signal(s);
        }
        touched
    }

    fn apply_status(&mut self, s: &TrunkStatus) {
        let sys = self.system(&s.identity);
        sys.locked = s.locked;
        sys.control_hz = s.control_hz;
        sys.since_s = s.since_s;
        sys.quality = s.quality;
        sys.control_frames = s.control_frames;
    }

    fn apply_grant(&mut self, g: &TrunkGrant) {
        let sys = self.system(&g.identity);
        if let Some(tg) = g.group {
            let r = sys.talkgroup(tg, g.at_s);
            r.last_seen = g.at_s;
            r.encrypted |= g.encrypted;
            if let Some(src) = g.source {
                r.radios_seen.insert(src);
                let radio = sys.radio(src, g.at_s);
                radio.last_seen = g.at_s;
                radio.encrypted |= g.encrypted;
                radio.group = Some(tg);
            }
        }
        if let Some(src) = g.source {
            let r = sys.radio(src, g.at_s);
            r.last_seen = g.at_s;
            r.encrypted |= g.encrypted;
        }
        if let Some(tgt) = g.target {
            let r = sys.radio(tgt, g.at_s);
            r.last_seen = g.at_s;
            r.encrypted |= g.encrypted;
        }
        if matches!(g.kind, GrantKind::PrivateVoice | GrantKind::PrivateData) && g.group.is_none() {
            if let (Some(src), Some(tgt)) = (g.source, g.target) {
                let r = sys.radio(src, g.at_s);
                r.group = Some(tgt);
            }
        }
    }

    /// Fold a grant into the session call log, skipping the control channel's
    /// steady repeats (the same call within a second).
    fn note_call(&mut self, g: &TrunkGrant) {
        let key = system_key(&g.identity);
        let dup = self.last_call.as_ref().is_some_and(|(k, grp, src, raw, at)| {
            *k == key && *grp == g.group && *src == g.source && *raw == g.channel.raw && g.at_s - *at < 1.0
        });
        if dup {
            return;
        }
        self.history.push(CallEntry {
            at_s: g.at_s,
            system: key.clone(),
            kind: g.kind,
            group: g.group,
            source: g.source,
            target: g.target,
            raw: g.channel.raw.clone(),
            hz: g.channel.hz,
            encrypted: g.encrypted,
            emergency: g.emergency,
        });
        self.last_call = Some((key, g.group, g.source, g.channel.raw.clone(), g.at_s));
        if self.history.len() > HISTORY_MAX {
            self.history.remove(0);
        }
    }

    /// Fold a control-channel message into the session signalling log.
    fn note_signal(&mut self, s: &TrunkSignal) {
        self.signals.push(SignalEntry {
            at_s: s.at_s,
            system: system_key(&s.identity),
            text: s.text.clone(),
            raw: s.raw.clone(),
        });
        if self.signals.len() > SIGNAL_MAX {
            self.signals.remove(0);
        }
    }

    fn apply_alias(&mut self, a: &TrunkAlias) {
        let sys = self.system(&a.identity);
        if a.is_group {
            sys.talkgroup(a.id, a.at_s).alias = a.name.clone();
        } else {
            sys.radio(a.id, a.at_s).alias = a.name.clone();
        }
    }

    fn apply_channel_freq(&mut self, c: &TrunkChannelFreq) {
        let sys = self.system(&c.identity);
        sys.channel_map.insert(c.lpcn, c.hz);
    }

    /// The system for an identity, created and de-duplicated by key.
    fn system(&mut self, id: &TrunkIdentity) -> &mut SystemRecord {
        let key = system_key(id);
        let sys = self.systems.entry(key.clone()).or_insert_with(|| SystemRecord {
            key: key.clone(),
            protocol: id.protocol,
            first_seen: 0.0,
            name_width: 200.0,
            ..SystemRecord::default()
        });
        update_identity(sys, id);
        sys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use declab_api::{GrantKind, TrunkChannel, TrunkProtocol};

    fn identity() -> TrunkIdentity {
        TrunkIdentity {
            protocol: TrunkProtocol::P25,
            nac: Some(0x293),
            control_hz: 851_000_000.0,
            ..TrunkIdentity::default()
        }
    }

    #[test]
    fn an_alias_fills_the_radio_s_ota_name() {
        let mut store = TrunkStore::default();
        let id = identity();
        let mut report = TrunkReport::default();
        report.aliases.push(declab_api::TrunkAlias {
            identity: id.clone(),
            is_group: false,
            id: 200062,
            name: "CRIO 0062".into(),
            at_s: 2.0,
        });
        store.apply(&report);
        let sys = store.systems.get(&SystemKey("p25-nac-293".into())).unwrap();
        assert_eq!(sys.radios[&200062].alias, "CRIO 0062");
    }

    #[test]
    fn a_grant_creates_a_talkgroup_and_radio() {
        let mut store = TrunkStore::default();
        let id = identity();
        let mut report = TrunkReport::default();
        report.status = Some(declab_api::TrunkStatus {
            identity: id.clone(),
            locked: true,
            control_hz: 851_000_000.0,
            ..declab_api::TrunkStatus::default()
        });
        report.grants.push(TrunkGrant {
            identity: id.clone(),
            kind: GrantKind::GroupVoice,
            group: Some(4001),
            source: Some(1234),
            target: None,
            channel: TrunkChannel { hz: Some(852_000_000.0), raw: "1-10".into(), ..TrunkChannel::default() },
            encrypted: false,
            emergency: false,
            priority: None,
            call: None,
            at_s: 1.0,
        });
        store.apply(&report);
        let sys = store.systems.get(&SystemKey("p25-nac-293".into())).unwrap();
        assert_eq!(sys.talkgroups.len(), 1);
        assert_eq!(sys.radios.len(), 1);
        assert!(sys.talkgroups[&4001].radios_seen.contains(&1234));
        assert_eq!(sys.radios[&1234].group, Some(4001));
        assert!(sys.locked);
    }

    #[test]
    fn a_frequency_fallback_key_is_used_without_identity() {
        // Before the NAC is known the key falls back to the control
        // frequency, so the system still has a stable file name.
        let mut store = TrunkStore::default();
        let mut id = identity();
        id.nac = None;
        let mut report = TrunkReport::default();
        report.grants.push(TrunkGrant {
            identity: id,
            kind: GrantKind::GroupVoice,
            group: Some(9),
            source: None,
            target: None,
            channel: TrunkChannel::default(),
            encrypted: false,
            emergency: false,
            priority: None,
            call: None,
            at_s: 0.0,
        });
        store.apply(&report);
        assert!(store.systems.contains_key(&SystemKey("p25-cc-851000".into())));
    }

    #[test]
    fn protocols_stay_in_separate_systems() {
        // P25 and TETRA on the same run must not cross-pollinate: each grant
        // lands in its own protocol-keyed system.
        let mut store = TrunkStore::default();
        let p25 = TrunkIdentity {
            protocol: TrunkProtocol::P25,
            nac: Some(0x293),
            control_hz: 851_000_000.0,
            ..TrunkIdentity::default()
        };
        let tetra = TrunkIdentity {
            protocol: TrunkProtocol::Tetra,
            mcc: Some(234),
            mnc: Some(1234),
            color_code: Some(17),
            control_hz: 412_958_000.0,
            ..TrunkIdentity::default()
        };
        for (id, tg) in [(p25, 4001u32), (tetra, 9001u32)] {
            let mut report = TrunkReport::default();
            report.status = Some(TrunkStatus {
                identity: id.clone(),
                locked: true,
                control_hz: id.control_hz,
                ..TrunkStatus::default()
            });
            report.grants.push(TrunkGrant {
                identity: id,
                kind: GrantKind::GroupVoice,
                group: Some(tg),
                source: Some(77),
                target: None,
                channel: TrunkChannel::default(),
                encrypted: false,
                emergency: false,
                priority: None,
                call: None,
                at_s: 0.0,
            });
            store.apply(&report);
        }
        let p25_key = SystemKey("p25-nac-293".into());
        let tetra_key = SystemKey("tetra-234-1234".into());
        assert_eq!(store.systems.len(), 2, "{:?}", store.systems.keys());
        assert!(store.systems[&p25_key].talkgroups.contains_key(&4001));
        assert!(!store.systems[&p25_key].talkgroups.contains_key(&9001));
        assert!(store.systems[&tetra_key].talkgroups.contains_key(&9001));
        assert_eq!(store.systems[&tetra_key].protocol, TrunkProtocol::Tetra);
    }

    #[test]
    fn grants_are_logged_and_deduplicated_in_history() {
        let mut store = TrunkStore::default();
        let id = identity();
        let mut report = TrunkReport::default();
        report.grants.push(TrunkGrant {
            identity: id.clone(),
            kind: GrantKind::GroupVoice,
            group: Some(4001),
            source: Some(1234),
            target: None,
            channel: TrunkChannel { hz: Some(852_000_000.0), raw: "1-10".into(), ..TrunkChannel::default() },
            encrypted: true,
            emergency: false,
            priority: None,
            call: None,
            at_s: 5.0,
        });
        store.apply(&report);
        assert_eq!(store.history.len(), 1);
        let e = &store.history[0];
        assert_eq!(e.group, Some(4001));
        assert_eq!(e.source, Some(1234));
        assert_eq!(e.raw, "1-10");
        assert!(e.encrypted);

        // The same grant repeated within a second is de-duplicated.
        store.apply(&report);
        assert_eq!(store.history.len(), 1);
    }

    #[test]
    fn signals_are_logged_with_their_system() {
        let mut store = TrunkStore::default();
        let mut report = TrunkReport::default();
        report.signals.push(TrunkSignal {
            identity: identity(),
            at_s: 1.5,
            text: "grant TG 4001".into(),
            raw: vec![0x1, 0x2, 0x3],
        });
        store.apply(&report);
        assert_eq!(store.signals.len(), 1);
        assert_eq!(store.signals[0].system, SystemKey("p25-nac-293".into()));
        assert_eq!(store.signals[0].text, "grant TG 4001");
        assert_eq!(store.signals[0].raw, vec![1, 2, 3]);
    }

    #[test]
    fn a_channel_frequency_maps_a_logical_channel() {
        let mut store = TrunkStore::default();
        let mut report = TrunkReport::default();
        report.channel_freqs.push(TrunkChannelFreq {
            identity: identity(),
            lpcn: 77,
            hz: 452_012_500.0,
        });
        store.apply(&report);
        let sys = &store.systems[&SystemKey("p25-nac-293".into())];
        assert_eq!(sys.resolve_channel(77), Some(452_012_500.0));
        // Unknown channels fall back to the manual band plan.
        assert_eq!(sys.resolve_channel(99), None);
    }
}
