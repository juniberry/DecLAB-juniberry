// made by CasualArclamp
//! Per-system persistence as `key=value` files.
//!
//! One file per system under the config directory's `trunk/` folder, named by
//! the key's file stem. The format is the same flat idiom as the GUI's
//! prefs, so it stays human-editable and needs no serialization crate:
//! values escape `%`, `=`, newlines and control characters as `%XX`, and
//! unknown keys are ignored so a newer reader opens an older file.

use std::path::PathBuf;

use crate::model::{Confidence, FollowChoice, FollowMode, RadioRecord, SystemKey, SystemRecord, TalkgroupRecord};

/// The trunk directory: `DECLAB_CONFIG_DIR/trunk`, else the platform config
/// directory's `trunk`.
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("DECLAB_CONFIG_DIR") {
        return Some(PathBuf::from(d).join("trunk"));
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("DecLAB"))
    } else {
        std::env::var_os("HOME").map(|d| PathBuf::from(d).join(".config").join("declab"))
    }?;
    Some(base.join("trunk"))
}

/// The file for a system key.
pub fn file(key: &SystemKey) -> Option<PathBuf> {
    Some(dir()?.join(format!("{}.kv", key.file_stem())))
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'%' => out.push_str("%25"),
            b'=' => out.push_str("%3D"),
            b'\n' => out.push_str("%0A"),
            b'\r' => out.push_str("%0D"),
            0x00..=0x1f | 0x7f => out.push_str(&format!("%{b:02X}")),
            _ => out.push(b as char),
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A record file's raw key/value pairs.
type Pairs = Vec<(String, String)>;

fn num<T: std::str::FromStr>(pairs: &Pairs, key: &str) -> Option<T> {
    pairs.iter().rev().find(|(k, _)| k == key).and_then(|(_, v)| v.parse().ok())
}

/// Load a system record, or `None` if its file is absent or unreadable.
pub fn load(key: &SystemKey) -> Option<SystemRecord> {
    let text = std::fs::read_to_string(file(key)?).ok()?;
    let pairs: Pairs = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#') && !l.is_empty())
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), unescape(v.trim())))
        .collect();
    let get = |k: &str| pairs.iter().rev().find(|(kk, _)| kk == k).map(|(_, v)| v.clone());

    let mut sys = SystemRecord {
        key: key.clone(),
        protocol: get("system.protocol").and_then(parse_protocol).unwrap_or_default(),
        system_name: get("system.name").unwrap_or_default(),
        site_name: get("system.site").unwrap_or_default(),
        wacn: num(&pairs, "system.wacn"),
        system_id: num(&pairs, "system.system_id"),
        rfss: num(&pairs, "system.rfss"),
        site: num(&pairs, "system.site_id"),
        nac: num(&pairs, "system.nac"),
        color_code: num(&pairs, "system.color_code"),
        mcc: num(&pairs, "system.mcc"),
        mnc: num(&pairs, "system.mnc"),
        location_area: num(&pairs, "system.location_area"),
        control_hz: num(&pairs, "system.control_hz").unwrap_or(0.0),
        first_seen: num(&pairs, "system.first_seen").unwrap_or(0.0),
        last_seen: num(&pairs, "system.last_seen").unwrap_or(0.0),
        announced: get("system.announced").is_some_and(|v| v == "1"),
        name_width: num(&pairs, "ui.name_width").unwrap_or(200.0),
        rules: crate::model::FollowRules {
            mode: get("rule.mode").and_then(parse_mode).unwrap_or_default(),
            follow_private: get("rule.follow_private").is_some_and(|v| v == "1"),
            follow_encrypted: get("rule.follow_encrypted").is_some_and(|v| v == "1"),
            emergency_always: get("rule.emergency_always").is_none_or(|v| v == "1"),
            max_followers: num(&pairs, "rule.max_followers").unwrap_or(4),
            hang_s: num(&pairs, "rule.hang_s").unwrap_or(4.0),
            preempt: get("rule.preempt").is_none_or(|v| v == "1"),
        },
        band_plan: crate::model::BandPlan {
            base_hz: num(&pairs, "band.base_hz").unwrap_or(0.0),
            step_hz: num(&pairs, "band.step_hz").unwrap_or(0.0),
        },
        ..SystemRecord::default()
    };
    for (k, _) in &pairs {
        let mut parts = k.split('.');
        match (parts.next(), parts.next()) {
            (Some("talkgroup"), Some(id)) => {
                let id: u32 = id.parse().ok().unwrap_or(0);
                let field = parts.next().unwrap_or("");
                let tg = sys.talkgroups.entry(id).or_insert_with(|| TalkgroupRecord { id, ..TalkgroupRecord::default() });
                fill_talkgroup(tg, field, &pairs);
            }
            (Some("radio"), Some(id)) => {
                let id: u32 = id.parse().ok().unwrap_or(0);
                let field = parts.next().unwrap_or("");
                let r = sys.radios.entry(id).or_insert_with(|| RadioRecord { id, ..RadioRecord::default() });
                fill_radio(r, field, &pairs);
            }
            (Some("chan"), Some(lpcn)) => {
                if let (Some(field), Some(v)) = (parts.next(), pairs.iter().rev().find(|(kk, _)| kk == k).map(|(_, v)| v.clone())) {
                    if field == "hz" && let Some(lpcn) = lpcn.parse::<u16>().ok() {
                        if let Ok(hz) = v.parse::<f64>() {
                            sys.channel_map.insert(lpcn, hz);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Some(sys)
}

fn fill_talkgroup(tg: &mut TalkgroupRecord, _field: &str, pairs: &Pairs) {
    let id = tg.id;
    let get = |f: &str| pairs.iter().rev().find(|(k, _)| k == &format!("talkgroup.{id}.{f}")).map(|(_, v)| v.clone());
    tg.name = get("name").unwrap_or_default();
    tg.alias = get("alias").unwrap_or_default();
    tg.tags = get("tags").unwrap_or_default();
    tg.notes = get("notes").unwrap_or_default();
    tg.confidence = get("confidence").and_then(parse_confidence).unwrap_or_default();
    tg.follow = get("follow").and_then(parse_follow).unwrap_or_default();
    tg.priority = get("priority").and_then(|v| v.parse().ok()).unwrap_or(0);
    tg.lockout = get("lockout").is_some_and(|v| v == "1");
    tg.record = get("record").is_some_and(|v| v == "1");
    tg.calls = get("calls").and_then(|v| v.parse().ok()).unwrap_or(0);
    tg.air_s = get("air_s").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    tg.first_seen = get("first_seen").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    tg.last_seen = get("last_seen").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    tg.encrypted = get("encrypted").is_some_and(|v| v == "1");
}

fn fill_radio(r: &mut RadioRecord, _field: &str, pairs: &Pairs) {
    let id = r.id;
    let get = |f: &str| pairs.iter().rev().find(|(k, _)| k == &format!("radio.{id}.{f}")).map(|(_, v)| v.clone());
    r.name = get("name").unwrap_or_default();
    r.alias = get("alias").unwrap_or_default();
    r.tags = get("tags").unwrap_or_default();
    r.notes = get("notes").unwrap_or_default();
    r.confidence = get("confidence").and_then(parse_confidence).unwrap_or_default();
    r.follow = get("follow").and_then(parse_follow).unwrap_or_default();
    r.priority = get("priority").and_then(|v| v.parse().ok()).unwrap_or(0);
    r.lockout = get("lockout").is_some_and(|v| v == "1");
    r.record = get("record").is_some_and(|v| v == "1");
    r.calls = get("calls").and_then(|v| v.parse().ok()).unwrap_or(0);
    r.talk_s = get("talk_s").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    r.group = get("group").and_then(|v| v.parse().ok());
    r.first_seen = get("first_seen").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    r.last_seen = get("last_seen").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    r.encrypted = get("encrypted").is_some_and(|v| v == "1");
}

/// Write a system record, atomically. `None` when the directory is unknown.
pub fn save(sys: &SystemRecord) -> std::io::Result<()> {
    let Some(path) = file(&sys.key) else { return Ok(()) };
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut out = String::new();
    out.push_str("# DecLAB trunk store v1\n");
    put(&mut out, "system.protocol", &format!("{:?}", sys.protocol).to_lowercase());
    put(&mut out, "system.name", &sys.system_name);
    put(&mut out, "system.site", &sys.site_name);
    put_opt(&mut out, "system.wacn", sys.wacn);
    put_opt(&mut out, "system.system_id", sys.system_id);
    put_opt(&mut out, "system.rfss", sys.rfss);
    put_opt(&mut out, "system.site_id", sys.site);
    put_opt(&mut out, "system.nac", sys.nac);
    put_opt(&mut out, "system.color_code", sys.color_code);
    put_opt(&mut out, "system.mcc", sys.mcc);
    put_opt(&mut out, "system.mnc", sys.mnc);
    put_opt(&mut out, "system.location_area", sys.location_area);
    put(&mut out, "system.control_hz", &format!("{:.0}", sys.control_hz));
    put(&mut out, "system.first_seen", &format!("{:.3}", sys.first_seen));
    put(&mut out, "system.last_seen", &format!("{:.3}", sys.last_seen));
    put(&mut out, "system.announced", if sys.announced { "1" } else { "0" });
    put(&mut out, "ui.name_width", &format!("{:.1}", sys.name_width));
    put(&mut out, "rule.mode", mode(&sys.rules.mode));
    put(&mut out, "rule.follow_private", if sys.rules.follow_private { "1" } else { "0" });
    put(&mut out, "rule.follow_encrypted", if sys.rules.follow_encrypted { "1" } else { "0" });
    put(&mut out, "rule.emergency_always", if sys.rules.emergency_always { "1" } else { "0" });
    put(&mut out, "rule.max_followers", &sys.rules.max_followers.to_string());
    put(&mut out, "rule.hang_s", &format!("{:.1}", sys.rules.hang_s));
    put(&mut out, "rule.preempt", if sys.rules.preempt { "1" } else { "0" });
    put(&mut out, "band.base_hz", &format!("{:.0}", sys.band_plan.base_hz));
    put(&mut out, "band.step_hz", &format!("{:.0}", sys.band_plan.step_hz));
    for (lpcn, hz) in &sys.channel_map {
        put(&mut out, &format!("chan.{lpcn}.hz"), &format!("{hz:.0}"));
    }
    for (id, tg) in &sys.talkgroups {
        put(&mut out, &format!("talkgroup.{id}.name"), &tg.name);
        put(&mut out, &format!("talkgroup.{id}.alias"), &tg.alias);
        put(&mut out, &format!("talkgroup.{id}.tags"), &tg.tags);
        put(&mut out, &format!("talkgroup.{id}.notes"), &tg.notes);
        put(&mut out, &format!("talkgroup.{id}.confidence"), confidence(&tg.confidence));
        put(&mut out, &format!("talkgroup.{id}.follow"), follow(&tg.follow));
        put(&mut out, &format!("talkgroup.{id}.priority"), &tg.priority.to_string());
        put(&mut out, &format!("talkgroup.{id}.lockout"), if tg.lockout { "1" } else { "0" });
        put(&mut out, &format!("talkgroup.{id}.record"), if tg.record { "1" } else { "0" });
        put(&mut out, &format!("talkgroup.{id}.calls"), &tg.calls.to_string());
        put(&mut out, &format!("talkgroup.{id}.air_s"), &format!("{:.3}", tg.air_s));
        put(&mut out, &format!("talkgroup.{id}.first_seen"), &format!("{:.3}", tg.first_seen));
        put(&mut out, &format!("talkgroup.{id}.last_seen"), &format!("{:.3}", tg.last_seen));
        put(&mut out, &format!("talkgroup.{id}.encrypted"), if tg.encrypted { "1" } else { "0" });
    }
    for (id, r) in &sys.radios {
        put(&mut out, &format!("radio.{id}.name"), &r.name);
        put(&mut out, &format!("radio.{id}.alias"), &r.alias);
        put(&mut out, &format!("radio.{id}.tags"), &r.tags);
        put(&mut out, &format!("radio.{id}.notes"), &r.notes);
        put(&mut out, &format!("radio.{id}.confidence"), confidence(&r.confidence));
        put(&mut out, &format!("radio.{id}.follow"), follow(&r.follow));
        put(&mut out, &format!("radio.{id}.priority"), &r.priority.to_string());
        put(&mut out, &format!("radio.{id}.lockout"), if r.lockout { "1" } else { "0" });
        put(&mut out, &format!("radio.{id}.record"), if r.record { "1" } else { "0" });
        put(&mut out, &format!("radio.{id}.calls"), &r.calls.to_string());
        put(&mut out, &format!("radio.{id}.talk_s"), &format!("{:.3}", r.talk_s));
        if let Some(g) = r.group {
            put(&mut out, &format!("radio.{id}.group"), &g.to_string());
        }
        put(&mut out, &format!("radio.{id}.first_seen"), &format!("{:.3}", r.first_seen));
        put(&mut out, &format!("radio.{id}.last_seen"), &format!("{:.3}", r.last_seen));
        put(&mut out, &format!("radio.{id}.encrypted"), if r.encrypted { "1" } else { "0" });
    }
    let tmp = path.with_extension("kv.tmp");
    std::fs::write(&tmp, &out)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn put(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push('=');
    out.push_str(&escape(value));
    out.push('\n');
}

fn put_opt<T: std::fmt::Display>(out: &mut String, key: &str, value: Option<T>) {
    if let Some(v) = value {
        put(out, key, &v.to_string());
    }
}

pub(crate) fn confidence(c: &Confidence) -> &'static str {
    match c {
        Confidence::Unknown => "unknown",
        Confidence::Suspected => "suspected",
        Confidence::Confirmed => "confirmed",
    }
}

pub(crate) fn follow(c: &FollowChoice) -> &'static str {
    match c {
        FollowChoice::Inherit => "inherit",
        FollowChoice::Always => "always",
        FollowChoice::Never => "never",
    }
}

fn mode(m: &FollowMode) -> &'static str {
    match m {
        FollowMode::Off => "off",
        FollowMode::All => "all",
        FollowMode::Selected => "selected",
    }
}

pub(crate) fn parse_confidence(s: String) -> Option<Confidence> {
    Some(match s.as_str() {
        "suspected" => Confidence::Suspected,
        "confirmed" => Confidence::Confirmed,
        _ => Confidence::Unknown,
    })
}

pub(crate) fn parse_follow(s: String) -> Option<FollowChoice> {
    Some(match s.as_str() {
        "always" => FollowChoice::Always,
        "never" => FollowChoice::Never,
        _ => FollowChoice::Inherit,
    })
}

fn parse_mode(s: String) -> Option<FollowMode> {
    Some(match s.as_str() {
        "off" => FollowMode::Off,
        "all" => FollowMode::All,
        _ => FollowMode::Selected,
    })
}

fn parse_protocol(s: String) -> Option<declab_api::TrunkProtocol> {
    use declab_api::TrunkProtocol::*;
    Some(match s.as_str() {
        "p25" => P25,
        "dmrtier3" => DmrTier3,
        "nxdn" => Nxdn,
        "tetra" => Tetra,
        _ => Unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use declab_api::TrunkProtocol;

    #[test]
    fn a_system_round_trips_through_its_file() {
        let dir = std::env::temp_dir().join(format!("declab-trunk-test-{}", std::process::id()));
        // Rust 2024: set_var is unsafe because it is process-global.
        unsafe { std::env::set_var("DECLAB_CONFIG_DIR", &dir) };
        let key = SystemKey("p25-nac-293".into());
        let mut sys = SystemRecord { key: key.clone(), protocol: TrunkProtocol::P25, ..SystemRecord::default() };
        sys.system_name = "County P25".into();
        sys.site_name = "North".into();
        sys.nac = Some(0x293);
        sys.control_hz = 851_000_000.0;
        sys.name_width = 180.0;
        sys.band_plan = crate::model::BandPlan { base_hz: 450_000_000.0, step_hz: 12_500.0 };
        sys.talkgroups.insert(4001, TalkgroupRecord {
            id: 4001,
            name: "Fire Dispatch".into(),
            alias: "FDO".into(),
            tags: "fire,dispatch".into(),
            notes: "north site".into(),
            confidence: Confidence::Confirmed,
            follow: FollowChoice::Always,
            priority: 7,
            lockout: false,
            record: true,
            calls: 12,
            air_s: 34.5,
            first_seen: 1.0,
            last_seen: 99.0,
            encrypted: false,
            ..TalkgroupRecord::default()
        });
        sys.radios.insert(1234, RadioRecord {
            id: 1234,
            name: "Engine 12".into(),
            alias: "E12".into(),
            follow: FollowChoice::Never,
            priority: 3,
            lockout: false,
            group: Some(4001),
            calls: 7,
            first_seen: 2.0,
            last_seen: 98.0,
            ..RadioRecord::default()
        });
        save(&sys).unwrap();
        let loaded = load(&key).unwrap();
        assert_eq!(loaded.system_name, "County P25");
        assert_eq!(loaded.site_name, "North");
        assert_eq!(loaded.nac, Some(0x293));
        assert_eq!(loaded.control_hz, 851_000_000.0);
        assert_eq!(loaded.name_width, 180.0);
        assert_eq!(loaded.band_plan.base_hz, 450_000_000.0);
        assert_eq!(loaded.band_plan.step_hz, 12_500.0);
        let tg = &loaded.talkgroups[&4001];
        assert_eq!(tg.name, "Fire Dispatch");
        assert_eq!(tg.alias, "FDO");
        assert_eq!(tg.tags, "fire,dispatch");
        assert_eq!(tg.notes, "north site");
        assert_eq!(tg.confidence, Confidence::Confirmed);
        assert_eq!(tg.follow, FollowChoice::Always);
        assert_eq!(tg.priority, 7);
        assert!(tg.record);
        assert_eq!(tg.calls, 12);
        let r = &loaded.radios[&1234];
        assert_eq!(r.name, "Engine 12");
        assert_eq!(r.alias, "E12");
        assert_eq!(r.follow, FollowChoice::Never);
        assert_eq!(r.priority, 3);
        assert_eq!(r.group, Some(4001));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
