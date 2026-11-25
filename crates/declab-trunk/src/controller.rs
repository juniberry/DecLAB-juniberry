// made by CasualArclamp
//! Follow-controller decisions, pure and testable.
//!
//! The GUI owns the VFOs and the host, so it cannot be unit-tested directly.
//! The bits of the follow policy that are worth getting exactly right —
//! which follower to evict when the VFOs are full, and when a follower has
//! hung long enough to close — live here as plain functions the GUI calls.

use std::time::Duration;

/// A follower VFO as the controller sees it. `slot` is the GUI's slot index,
/// kept so the decision can be mapped back to the slot to close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Follower {
    pub slot: usize,
    /// 0..=9, higher wins.
    pub priority: u8,
}

/// Which follower to close to make room for a grant at `incoming` priority,
/// or `None` when no follower should be evicted.
///
/// - With `preempt` off, never evict: the caller reports "no follower free".
/// - With `preempt` on, evict the lowest-priority follower whose priority is
///   strictly below `incoming` (so an emergency, priority 9, is never kicked,
///   and an equal-priority call never kicks its peer).
pub fn choose_victim(followers: &[Follower], preempt: bool, incoming: u8) -> Option<usize> {
    if !preempt {
        return None;
    }
    followers
        .iter()
        .filter(|f| f.priority < incoming)
        .min_by_key(|f| f.priority)
        .map(|f| f.slot)
}

/// Whether a follower has been quiet long enough to close: both its grant and
/// its last lock/audio are older than `hang`.
pub fn stale(wanted_age: Duration, busy_age: Duration, hang: Duration) -> bool {
    wanted_age > hang && busy_age > hang
}

#[cfg(test)]
mod tests {
    use super::*;

    fn followers(slots: &[u8]) -> Vec<Follower> {
        slots.iter().enumerate().map(|(slot, &priority)| Follower { slot, priority }).collect()
    }

    #[test]
    fn preempt_off_never_evicts() {
        assert_eq!(choose_victim(&followers(&[1, 2, 3]), false, 9), None);
    }

    #[test]
    fn preempt_evicts_the_lowest_priority_below_incoming() {
        assert_eq!(choose_victim(&followers(&[5, 1, 7]), true, 4), Some(1));
    }

    #[test]
    fn an_equal_or_higher_priority_follower_is_not_evicted() {
        assert_eq!(choose_victim(&followers(&[5, 4]), true, 4), None);
        assert_eq!(choose_victim(&followers(&[5, 6]), true, 4), None);
    }

    #[test]
    fn an_emergency_never_gets_evicted() {
        // An emergency (incoming 9) evicts the lowest; a priority-9 follower
        // is not a victim of anything.
        assert_eq!(choose_victim(&followers(&[9, 2]), true, 9), Some(1));
        assert_eq!(choose_victim(&followers(&[9, 9]), true, 9), None);
    }

    #[test]
    fn a_follower_closes_only_after_grant_and_voice_are_stale() {
        let hang = Duration::from_secs(4);
        assert!(!stale(Duration::from_secs(3), Duration::from_secs(3), hang));
        assert!(!stale(Duration::from_secs(5), Duration::from_secs(3), hang));
        assert!(!stale(Duration::from_secs(3), Duration::from_secs(5), hang));
        assert!(stale(Duration::from_secs(5), Duration::from_secs(5), hang));
    }
}
