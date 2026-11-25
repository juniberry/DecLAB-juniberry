// made by CasualArclamp
//! Follow-rule evaluation.
//!
//! The store keeps the facts and the user's choices; this module turns a
//! grant into a decision. The GUI still owns the VFOs: it calls
//! [`follow_priority`] per grant, and on `Some(priority)` opens or refreshes
//! a follower (preempting a lower-priority one when the limit is reached),
//! and on `None` leaves the grant alone. This keeps the rule logic testable
//! without a window.

use declab_api::GrantKind;

use crate::model::{FollowChoice, FollowMode, FollowRules, RadioRecord, TalkgroupRecord};

/// The priority to follow a grant at, or `None` to ignore it.
///
/// Precedence (documented in the UI): a `lockout` or `Never` on either the
/// talkgroup or the source radio vetoes; `Always` on either accepts; otherwise
/// the system mode decides. Encrypted and data calls are skipped unless the
/// rules allow them; an emergency call overrides when `emergency_always`.
pub fn follow_priority(
    rules: &FollowRules,
    tg: Option<&TalkgroupRecord>,
    radio: Option<&RadioRecord>,
    kind: GrantKind,
    group: Option<u32>,
    encrypted: bool,
    emergency: bool,
) -> Option<u8> {
    if rules.mode == FollowMode::Off {
        return None;
    }
    // Vetoes: lockout and Never on either side.
    if tg.is_some_and(|t| t.lockout)
        || radio.is_some_and(|r| r.lockout)
        || tg.is_some_and(|t| t.follow == FollowChoice::Never)
        || radio.is_some_and(|r| r.follow == FollowChoice::Never)
    {
        return None;
    }
    // Voice only in this first cut; data and telephone grants are ignored.
    if !matches!(kind, GrantKind::GroupVoice | GrantKind::PrivateVoice | GrantKind::Broadcast | GrantKind::Emergency) {
        return None;
    }
    if encrypted && !rules.follow_encrypted && !(emergency && rules.emergency_always) {
        return None;
    }
    if group.is_none() && !rules.follow_private {
        // A private call needs the private switch or an explicit choice.
        let wanted = tg.is_some_and(|t| t.follow == FollowChoice::Always)
            || radio.is_some_and(|r| r.follow == FollowChoice::Always);
        if !wanted {
            return None;
        }
    }

    let mut priority = 0u8;
    let mut chosen = false;
    if let Some(t) = tg
        && t.follow == FollowChoice::Always
    {
        priority = priority.max(t.priority);
        chosen = true;
    }
    if let Some(r) = radio
        && r.follow == FollowChoice::Always
    {
        priority = priority.max(r.priority);
        chosen = true;
    }
    if rules.mode == FollowMode::All {
        chosen = true;
    }
    if emergency && rules.emergency_always {
        chosen = true;
        priority = priority.max(9);
    }
    if !chosen {
        return None;
    }
    Some(priority)
}

#[cfg(test)]
mod tests {
    use super::*;
    use declab_api::GrantKind;
    use crate::model::{RadioRecord, TalkgroupRecord};

    #[test]
    fn selected_mode_follows_only_always() {
        let rules = FollowRules::default();
        assert_eq!(follow_priority(&rules, None, None, GrantKind::GroupVoice, Some(9), false, false), None);
        let tg = TalkgroupRecord { id: 9, follow: FollowChoice::Always, ..TalkgroupRecord::default() };
        assert_eq!(follow_priority(&rules, Some(&tg), None, GrantKind::GroupVoice, Some(9), false, false), Some(0));
    }

    #[test]
    fn never_and_lockout_veto() {
        let rules = FollowRules { mode: FollowMode::All, ..FollowRules::default() };
        let tg = TalkgroupRecord { id: 9, follow: FollowChoice::Never, ..TalkgroupRecord::default() };
        assert_eq!(follow_priority(&rules, Some(&tg), None, GrantKind::GroupVoice, Some(9), false, false), None);
        let tg = TalkgroupRecord { id: 9, lockout: true, ..TalkgroupRecord::default() };
        assert_eq!(follow_priority(&rules, Some(&tg), None, GrantKind::GroupVoice, Some(9), false, false), None);
    }

    #[test]
    fn encrypted_and_private_are_gated() {
        let rules = FollowRules { mode: FollowMode::All, ..FollowRules::default() };
        assert_eq!(follow_priority(&rules, None, None, GrantKind::GroupVoice, Some(9), true, false), None);
        assert_eq!(follow_priority(&rules, None, None, GrantKind::PrivateVoice, None, false, false), None);
        // An explicit choice overrides the private gate.
        let r = RadioRecord { id: 1, follow: FollowChoice::Always, ..RadioRecord::default() };
        assert_eq!(follow_priority(&rules, None, Some(&r), GrantKind::PrivateVoice, None, false, false), Some(0));
    }

    #[test]
    fn emergency_overrides_and_gets_top_priority() {
        let rules = FollowRules { mode: FollowMode::Selected, ..FollowRules::default() };
        assert_eq!(follow_priority(&rules, None, None, GrantKind::GroupVoice, Some(9), false, true), Some(9));
    }
}
