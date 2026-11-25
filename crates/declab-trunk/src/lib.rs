// made by CasualArclamp
//! Trunk-tracking store and follow rules.
//!
//! The GUI owns one [`store::TrunkStore`], feeds it the [`declab_api`]
//! `TrunkReport`s the decoders emit, and renders the resulting per-system
//! talkgroup and radio tables. [`persist`] keeps the user's names, tags,
//! notes and confidence across runs, one `key=value` file per system.
//!
//! This crate has no egui and no serialization dependency: it is pure data
//! and rules, so it can be unit-tested without a window and reused by a CLI
//! trunk mode later.

pub mod controller;
pub mod csv;
pub mod key;
pub mod model;
pub mod persist;
pub mod rules;
pub mod store;

pub use controller::{Follower, choose_victim, stale};
pub use model::{
    BandPlan, CallEntry, Confidence, FollowChoice, FollowMode, FollowRules, RadioRecord,
    SignalEntry, SystemKey, SystemRecord, TalkgroupRecord,
};
pub use store::TrunkStore;
