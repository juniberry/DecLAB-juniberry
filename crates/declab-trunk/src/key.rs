// made by CasualArclamp
//! System-key derivation.
//!
//! A system key must be stable across retunes and restarts and independent of
//! the user's display name. It prefers the most stable fields the protocol
//! knows; a system first seen before its network identity is known gets a
//! weaker key, and [`crate::store`] migrates its records to the stronger key
//! once the identity arrives.

use declab_api::{TrunkIdentity, TrunkProtocol};

use crate::model::SystemKey;

/// The key for an identity, preferring stable fields.
pub fn system_key(id: &TrunkIdentity) -> SystemKey {
    if !id.key.is_empty() {
        return SystemKey(id.key.clone());
    }
    let khz = (id.control_hz / 1000.0).round() as u64;
    match id.protocol {
        TrunkProtocol::P25 => match (id.nac, id.wacn, id.system_id) {
            // The NAC is in every frame, so it is known from the first block
            // and is unique per site: the most stable key.
            (Some(n), _, _) => SystemKey(format!("p25-nac-{n:03X}")),
            (None, Some(w), Some(s)) => SystemKey(format!("p25-{w:05X}-{s:04X}")),
            _ => SystemKey(format!("p25-cc-{khz}")),
        },
        TrunkProtocol::DmrTier3 => match (id.system_id, id.color_code) {
            (Some(s), _) => SystemKey(format!("dmr-{s:04X}")),
            (None, Some(c)) => SystemKey(format!("dmr-cc-{khz}-{c}")),
            (None, None) => SystemKey(format!("dmr-cc-{khz}")),
        },
        TrunkProtocol::Nxdn => match id.system_id {
            Some(s) => SystemKey(format!("nxdn-{s:04X}")),
            None => SystemKey(format!("nxdn-cc-{khz}")),
        },
        TrunkProtocol::Tetra => match (id.mcc, id.mnc) {
            (Some(m), Some(n)) => SystemKey(format!("tetra-{m}-{n}")),
            _ => SystemKey(format!("tetra-cc-{khz}")),
        },
        TrunkProtocol::Unknown => SystemKey(format!("cc-{khz}")),
    }
}

/// A second, natural identity used to find a system when its key improves:
/// two keys that share this id are the same system. For P25 the NAC is unique
/// per site and known from the first frame; elsewhere the control frequency
/// is the best early clue.
pub fn natural_id(id: &TrunkIdentity) -> String {
    if !id.key.is_empty() {
        return id.key.clone();
    }
    let khz = (id.control_hz / 1000.0).round() as u64;
    match id.protocol {
        TrunkProtocol::P25 => match id.nac {
            Some(n) => format!("p25-{n:03X}"),
            None => format!("p25-{khz}"),
        },
        TrunkProtocol::Tetra => match (id.mcc, id.mnc) {
            (Some(m), Some(n)) => format!("tetra-{m}-{n}"),
            _ => format!("tetra-{khz}"),
        },
        _ => format!("{khz}"),
    }
}

