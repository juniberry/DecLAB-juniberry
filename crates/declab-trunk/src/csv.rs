// made by CasualArclamp
//! CSV import/export for one system's talkgroups and radios.
//!
//! The format is a documented generic CSV (RFC 4180 quoting), so it opens in
//! a spreadsheet and round-trips:
//!
//! ```text
//! type,id,name,alias,tags,notes,confidence,follow,priority,lockout
//! talkgroup,4001,Fire Dispatch,FDO,"fire,dispatch",north site,confirmed,always,7,0
//! radio,1234,Engine 12,E12,,,unknown,inherit,0,0
//! ```
//!
//! Import writes the editable fields onto a record, creating it if the id is
//! unknown; it never touches the counters or first/last-seen times.

use crate::model::{Confidence, FollowChoice, RadioRecord, SystemRecord, TalkgroupRecord};

const HEADER: &str = "type,id,name,alias,tags,notes,confidence,follow,priority,lockout";

/// Export a system to CSV text.
pub fn export(sys: &SystemRecord) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    for (id, tg) in &sys.talkgroups {
        out.push_str(&record(
            "talkgroup", *id, &tg.name, &tg.alias, &tg.tags, &tg.notes, tg.confidence, tg.follow,
            tg.priority, tg.lockout,
        ));
        out.push('\n');
    }
    for (id, r) in &sys.radios {
        out.push_str(&record(
            "radio", *id, &r.name, &r.alias, &r.tags, &r.notes, r.confidence, r.follow,
            r.priority, r.lockout,
        ));
        out.push('\n');
    }
    out
}

fn record(
    kind: &str,
    id: u32,
    name: &str,
    alias: &str,
    tags: &str,
    notes: &str,
    confidence: Confidence,
    follow: FollowChoice,
    priority: u8,
    lockout: bool,
) -> String {
    let fields = [
        kind.to_string(),
        id.to_string(),
        name.to_string(),
        alias.to_string(),
        tags.to_string(),
        notes.to_string(),
        crate::persist::confidence(&confidence).to_string(),
        crate::persist::follow(&follow).to_string(),
        priority.to_string(),
        (lockout as u8).to_string(),
    ];
    let mut line = String::new();
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            line.push(',');
        }
        line.push_str(&csv_field(f));
    }
    line
}

/// Quote a single field with RFC 4180 rules.
fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Import CSV text into a system, writing editable fields onto records and
/// creating them when the id is unknown. Returns the number of data rows read,
/// or an error describing a malformed row.
pub fn import(sys: &mut SystemRecord, text: &str) -> Result<usize, String> {
    let mut count = 0;
    for (line_no, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields = parse_line(line)?;
        if fields.len() != 10 {
            return Err(format!("line {}: expected 10 fields, got {}", line_no + 1, fields.len()));
        }
        // Skip the header row by shape, not position.
        if fields[0] == "type" && fields[1] == "id" {
            continue;
        }
        let kind = fields[0].trim();
        if kind != "talkgroup" && kind != "radio" {
            return Err(format!("line {}: unknown type '{}'", line_no + 1, kind));
        }
        let id: u32 = fields[1].trim().parse().map_err(|_| format!("line {}: bad id '{}'", line_no + 1, fields[1]))?;
        let confidence = crate::persist::parse_confidence(fields[6].trim().to_string()).unwrap_or_default();
        let follow = crate::persist::parse_follow(fields[7].trim().to_string()).unwrap_or_default();
        let priority: u8 = fields[8].trim().parse().unwrap_or(0);
        let lockout = fields[9].trim() == "1";

        if kind == "talkgroup" {
            let tg = sys
                .talkgroups
                .entry(id)
                .or_insert_with(|| TalkgroupRecord { id, ..TalkgroupRecord::default() });
            tg.name = fields[2].clone();
            tg.alias = fields[3].clone();
            tg.tags = fields[4].clone();
            tg.notes = fields[5].clone();
            tg.confidence = confidence;
            tg.follow = follow;
            tg.priority = priority;
            tg.lockout = lockout;
        } else {
            let r = sys.radios.entry(id).or_insert_with(|| RadioRecord { id, ..RadioRecord::default() });
            r.name = fields[2].clone();
            r.alias = fields[3].clone();
            r.tags = fields[4].clone();
            r.notes = fields[5].clone();
            r.confidence = confidence;
            r.follow = follow;
            r.priority = priority;
            r.lockout = lockout;
        }
        count += 1;
    }
    Ok(count)
}

/// Split one CSV line into fields, honouring quoted fields and doubled quotes.
fn parse_line(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    if in_quotes {
        return Err("unterminated quoted field".into());
    }
    fields.push(cur);
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SystemKey;

    fn sample() -> SystemRecord {
        let mut sys = SystemRecord { key: SystemKey("p25-nac-293".into()), ..SystemRecord::default() };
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
            ..TalkgroupRecord::default()
        });
        sys.radios.insert(1234, RadioRecord {
            id: 1234,
            name: "Engine 12".into(),
            alias: "E12".into(),
            follow: FollowChoice::Never,
            priority: 3,
            ..RadioRecord::default()
        });
        sys
    }

    #[test]
    fn a_system_round_trips_through_csv() {
        let text = export(&sample());
        let mut out = SystemRecord { key: SystemKey("p25-nac-293".into()), ..SystemRecord::default() };
        let n = import(&mut out, &text).unwrap();
        assert_eq!(n, 2);
        let tg = &out.talkgroups[&4001];
        assert_eq!(tg.name, "Fire Dispatch");
        assert_eq!(tg.alias, "FDO");
        assert_eq!(tg.tags, "fire,dispatch");
        assert_eq!(tg.notes, "north site");
        assert_eq!(tg.confidence, Confidence::Confirmed);
        assert_eq!(tg.follow, FollowChoice::Always);
        assert_eq!(tg.priority, 7);
        let r = &out.radios[&1234];
        assert_eq!(r.name, "Engine 12");
        assert_eq!(r.follow, FollowChoice::Never);
        assert_eq!(r.priority, 3);
    }

    #[test]
    fn fields_with_commas_and_quotes_are_quoted() {
        let mut sys = SystemRecord { key: SystemKey("p25-nac-293".into()), ..SystemRecord::default() };
        sys.talkgroups.insert(7, TalkgroupRecord {
            id: 7,
            name: "a, \"quoted\" name".into(),
            tags: "fire,dispatch".into(),
            ..TalkgroupRecord::default()
        });
        let text = export(&sys);
        assert!(text.contains("\"a, \"\"quoted\"\" name\""));
        assert!(text.contains("\"fire,dispatch\""));
    }

    #[test]
    fn import_skips_the_header_and_creates_records() {
        let text = "type,id,name,alias,tags,notes,confidence,follow,priority,lockout\n\
                    talkgroup,9,New TG,,,a note,suspected,inherit,5,1\n";
        let mut sys = SystemRecord { key: SystemKey("p25-nac-293".into()), ..SystemRecord::default() };
        let n = import(&mut sys, text).unwrap();
        assert_eq!(n, 1);
        let tg = &sys.talkgroups[&9];
        assert_eq!(tg.name, "New TG");
        assert_eq!(tg.notes, "a note");
        assert_eq!(tg.confidence, Confidence::Suspected);
        assert_eq!(tg.priority, 5);
        assert!(tg.lockout);
    }
}
