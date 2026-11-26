// made by CasualArclamp
//! The trunk-tracking data model: systems, talkgroups and radios.
//!
//! A [`SystemRecord`] is keyed by a stable [`SystemKey`] derived from the
//! protocol and the identity fields the decoder reports (see [`crate::key`]).
//! Everything the user edits — names, tags, notes, confidence — lives on a
//! [`TalkgroupRecord`] or [`RadioRecord`], and is persisted per system by
//! [`crate::persist`].
//!
//! Talkgroups and radios each carry two name fields: `name` (user-defined)
//! and `alias` (over the air), so an observed alias survives a rename.

use std::collections::{BTreeMap, BTreeSet};

use declab_api::{GrantKind, TrunkProtocol};

/// A stable identity for a system, filename-safe and independent of its
/// display name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct SystemKey(pub String);

impl SystemKey {
    /// A filename-safe form of the key: the same string with every character
    /// that is not alphanumeric, `-` or `_` replaced by `_`.
    pub fn file_stem(&self) -> String {
        self.0
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect()
    }
}

impl std::fmt::Display for SystemKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// How sure the user is that the name/role is right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Confidence {
    #[default]
    Unknown,
    Suspected,
    Confirmed,
}

/// What a record asks of the follow rules, when the system mode lets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FollowChoice {
    /// Fall back to the system mode.
    #[default]
    Inherit,
    /// Always follow calls on this talkgroup/radio.
    Always,
    /// Never follow calls on this talkgroup/radio.
    Never,
}

/// The system's default follow behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FollowMode {
    Off,
    All,
    #[default]
    Selected,
}

/// Per-system follow rules, with global defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct FollowRules {
    pub mode: FollowMode,
    pub follow_private: bool,
    pub follow_encrypted: bool,
    pub emergency_always: bool,
    /// Followers at once (1..=8), default 4.
    pub max_followers: usize,
    /// Seconds a follower stays after its grant and voice stop.
    pub hang_s: f32,
    /// Replace a lower-priority follower when the limit is reached.
    pub preempt: bool,
}

impl Default for FollowRules {
    fn default() -> Self {
        FollowRules {
            mode: FollowMode::Selected,
            follow_private: false,
            follow_encrypted: false,
            emergency_always: true,
            max_followers: 4,
            hang_s: 4.0,
            preempt: true,
        }
    }
}

/// A linear logical-channel→frequency plan for a system: `base_hz + lpcn *
/// step_hz`. Empty (`step_hz == 0`) until the user enters one or the decoder
/// discovers a channel announcement.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BandPlan {
    pub base_hz: f64,
    pub step_hz: f64,
}

impl BandPlan {
    /// Resolve a logical channel number to a frequency, or `None` when the
    /// plan is unset.
    pub fn resolve(&self, lpcn: u16) -> Option<f64> {
        if self.step_hz <= 0.0 {
            return None;
        }
        Some(self.base_hz + f64::from(lpcn) * self.step_hz)
    }
}

/// One talkgroup heard on a system.
#[derive(Debug, Clone, Default)]
pub struct TalkgroupRecord {
    pub id: u32,
    /// User-defined name.
    pub name: String,
    /// Over-the-air alias, auto-filled.
    pub alias: String,
    /// Comma-separated freeform tags.
    pub tags: String,
    pub notes: String,
    pub confidence: Confidence,
    pub follow: FollowChoice,
    /// 0..=9, higher wins when followers contend.
    pub priority: u8,
    pub lockout: bool,
    /// Record this talkgroup's calls to WAV when followed.
    pub record: bool,
    /// Calls carried (a transmission).
    pub calls: u32,
    /// Time on the air, seconds.
    pub air_s: f64,
    /// Distinct radios heard talking on it (session only, not persisted).
    pub radios_seen: BTreeSet<u32>,
    pub first_seen: f64,
    pub last_seen: f64,
    pub encrypted: bool,
}

/// One radio (unit, subscriber) heard on a system.
#[derive(Debug, Clone, Default)]
pub struct RadioRecord {
    pub id: u32,
    /// User-defined name.
    pub name: String,
    /// Over-the-air alias, auto-filled.
    pub alias: String,
    /// Comma-separated freeform tags.
    pub tags: String,
    pub notes: String,
    pub confidence: Confidence,
    pub follow: FollowChoice,
    pub priority: u8,
    pub lockout: bool,
    /// Record this radio's calls to WAV when followed.
    pub record: bool,
    pub calls: u32,
    pub talk_s: f64,
    /// The group it last talked on, if any.
    pub group: Option<u32>,
    pub first_seen: f64,
    pub last_seen: f64,
    pub encrypted: bool,
}

/// One system, with the identity fields and its records.
#[derive(Debug, Clone, Default)]
pub struct SystemRecord {
    pub key: SystemKey,
    pub protocol: TrunkProtocol,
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
    /// The control channel frequency last seen, Hz.
    pub control_hz: f64,
    /// Whether the control channel is currently locked.
    pub locked: bool,
    /// Stream time of the last lock acquisition.
    pub since_s: f64,
    pub quality: Option<f32>,
    pub control_frames: u64,
    pub first_seen: f64,
    pub last_seen: f64,
    /// The banner for this system has been shown.
    pub announced: bool,
    pub rules: FollowRules,
    /// The LPCN→frequency plan for resolving channel numbers (DMR Tier III).
    pub band_plan: BandPlan,
    /// Per-channel frequencies announced by the network (DMR `Chan_Freq`).
    pub channel_map: BTreeMap<u16, f64>,
    /// The width of the name column in the trunk page, points (adjustable).
    pub name_width: f32,
    pub talkgroups: BTreeMap<u32, TalkgroupRecord>,
    pub radios: BTreeMap<u32, RadioRecord>,
}

impl SystemRecord {
    /// A talkgroup record, created on first sight.
    pub fn talkgroup(&mut self, id: u32, now: f64) -> &mut TalkgroupRecord {
        self.touch(now);
        self.talkgroups.entry(id).or_insert_with(|| TalkgroupRecord { id, first_seen: now, ..TalkgroupRecord::default() })
    }

    /// A radio record, created on first sight.
    pub fn radio(&mut self, id: u32, now: f64) -> &mut RadioRecord {
        self.touch(now);
        self.radios.entry(id).or_insert_with(|| RadioRecord { id, first_seen: now, ..RadioRecord::default() })
    }

    /// Resolve a logical channel number to a frequency: an announced
    /// per-channel mapping first, else the manual linear band plan.
    pub fn resolve_channel(&self, lpcn: u16) -> Option<f64> {
        if let Some(hz) = self.channel_map.get(&lpcn) {
            return Some(*hz);
        }
        self.band_plan.resolve(lpcn)
    }

    fn touch(&mut self, now: f64) {
        if self.first_seen == 0.0 {
            self.first_seen = now;
        }
        if now > self.last_seen {
            self.last_seen = now;
        }
    }
}

/// One grant folded into the session's call log.
#[derive(Debug, Clone)]
pub struct CallEntry {
    pub at_s: f64,
    pub system: SystemKey,
    pub kind: GrantKind,
    pub group: Option<u32>,
    pub source: Option<u32>,
    pub target: Option<u32>,
    /// The raw channel identifier ("LPCN 4 TS2", "band 1 ch 0x10").
    pub raw: String,
    pub hz: Option<f64>,
    pub encrypted: bool,
    pub emergency: bool,
}

/// One decoded control-channel message, in the session's signalling log.
#[derive(Debug, Clone)]
pub struct SignalEntry {
    pub at_s: f64,
    pub system: SystemKey,
    pub text: String,
    /// Raw bytes when the message was not fully decoded.
    pub raw: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_band_plan_resolves_a_channel_number() {
        let plan = BandPlan { base_hz: 450_000_000.0, step_hz: 12_500.0 };
        assert_eq!(plan.resolve(0), Some(450_000_000.0));
        assert_eq!(plan.resolve(77), Some(450_000_000.0 + 77.0 * 12_500.0));
    }

    #[test]
    fn an_unset_band_plan_resolves_nothing() {
        let plan = BandPlan::default();
        assert_eq!(plan.resolve(77), None);
    }
}
