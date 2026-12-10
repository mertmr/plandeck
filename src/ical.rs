//! iCalendar (.ics) export (RFC 5545): leaf tasks as floating local-time events, milestones as
//! all-day events on their finish date, with stable UIDs derived from project name and task UID.

use crate::model::{fmt_datetime, Project};
use chrono::{DateTime, Duration, Utc};

const CRLF: &str = "\r\n";
const FOLD: usize = 75;

/// The plan as an iCalendar file.
pub fn export(p: &Project) -> String { export_at(p, Utc::now()) }

/// The plan as an iCalendar file with a fixed `DTSTAMP`, for reproducible exports and tests.
pub fn export_at(p: &Project, stamp: DateTime<Utc>) -> String {
    let (mut out, name) = (String::new(), esc(&p.name));
    let (cal_name, name_prop) = (format!("X-WR-CALNAME:{name}"), format!("NAME:{name}"));
    for l in ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//PlanDeck//PlanDeck calendar export//EN", "CALSCALE:GREGORIAN", "METHOD:PUBLISH", &cal_name, "X-WR-CALDESC:Tasks and milestones exported from PlanDeck", &name_prop] { line(&mut out, l); }
    let (stamp, parents, wbs, tag) = (stamp.format("%Y%m%dT%H%M%SZ").to_string(), p.parents(), p.wbs_numbers(), project_tag(p));
    for (i, t) in p.tasks.iter().enumerate() {
        if t.summary { continue; }
        let (ds, de) = if t.is_milestone() {
            let d = t.finish.date();
            let next = d.succ_opt().unwrap_or_else(|| d + Duration::days(1));
            (format!("DTSTART;VALUE=DATE:{}", d.format("%Y%m%d")), format!("DTEND;VALUE=DATE:{}", next.format("%Y%m%d")))
        } else {
            let end = t.finish.max(t.start + Duration::minutes(30));
            (format!("DTSTART:{}", t.start.format("%Y%m%dT%H%M%S")), format!("DTEND:{}", end.format("%Y%m%dT%H%M%S")))
        };
        for l in ["BEGIN:VEVENT", &format!("UID:{tag:016x}-task-{}@plandeck", t.uid), &format!("DTSTAMP:{stamp}"), &ds, &de, &format!("SUMMARY:{}", esc(&t.name))] { line(&mut out, l); }
        let facts = [
            t.is_milestone().then(|| "Milestone".into()),
            wbs.get(i).filter(|n| !n.is_empty()).map(|n| format!("WBS {n}")),
            (!t.assignments.is_empty()).then(|| format!("Assigned to: {}", p.resource_names(t))),
            (!t.is_milestone()).then(|| p.fmt_dur(t.duration)),
            Some(format!("{}% complete", t.percent)),
            parents[i].map(|pi| format!("Phase: {}", p.tasks[pi].name)),
            t.deadline.map(|d| format!("Deadline: {}", fmt_datetime(d))),
        ].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let desc = match t.notes.trim() { "" => facts, n if facts.is_empty() => n.into(), n => format!("{facts}\n\n{n}") };
        if !desc.is_empty() { line(&mut out, &format!("DESCRIPTION:{}", esc(&desc))); }
        let cats: Vec<_> = [Some(p.name.as_str()), parents[i].map(|pi| p.tasks[pi].name.as_str())]
            .into_iter().flatten().filter(|s| !s.trim().is_empty()).map(esc).collect();
        if !cats.is_empty() { line(&mut out, &format!("CATEGORIES:{}", cats.join(","))); }
        for l in ["TRANSP:TRANSPARENT", "STATUS:CONFIRMED", "END:VEVENT"] { line(&mut out, l); }
    }
    line(&mut out, "END:VCALENDAR");
    out
}

/// Stable FNV-1a fingerprint of the project name so UIDs survive schedule/manager edits.
fn project_tag(p: &Project) -> u64 { p.name.trim().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) }

/// Escape text per RFC 5545 §3.3.11, preserving UTF-8 and tabs while stripping other controls.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.replace("\r\n", "\n").replace('\r', "\n").chars() {
        match c {
            '\\' => out.push_str("\\\\"), ';' => out.push_str("\\;"), ',' => out.push_str("\\,"), '\n' => out.push_str("\\n"),
            c if c.is_control() && c != '\t' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Append one content line, folded at 75 octets on a UTF-8 boundary (continuations start with ' ').
fn line(out: &mut String, mut s: &str) {
    let mut limit = FOLD;
    loop {
        let mut end = s.len().min(limit);
        while end > 0 && !s.is_char_boundary(end) { end -= 1; }
        if end == 0 && !s.is_empty() { end = s.chars().next().unwrap().len_utf8(); }
        out.push_str(&s[..end]); out.push_str(CRLF);
        s = &s[end..];
        if s.is_empty() { break; }
        out.push(' '); limit = FOLD - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn sample() -> Project { Project::sample(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap()) }
    fn stamp() -> DateTime<Utc> { DateTime::from_timestamp(1_767_225_600, 0).unwrap() }
    fn value<'a>(e: &'a [String], key: &str) -> Option<&'a str> { e.iter().find_map(|l| l.strip_prefix(key)) }

    fn unfold(ics: &str) -> Vec<String> {
        ics.split(CRLF).filter(|l| !l.is_empty()).fold(vec![], |mut out: Vec<String>, l| {
            if let Some(r) = l.strip_prefix(' ') { out.last_mut().expect("continuation without a line").push_str(r); } else { out.push(l.into()); }
            out
        })
    }

    fn events(lines: &[String]) -> Vec<Vec<String>> {
        let (mut out, mut cur) = (vec![], None::<Vec<String>>);
        for l in lines {
            match l.as_str() { "BEGIN:VEVENT" => cur = Some(vec![]), "END:VEVENT" => out.extend(cur.take()), _ => if let Some(c) = cur.as_mut() { c.push(l.clone()); } }
        }
        out
    }

    #[test]
    fn a_valid_calendar_with_one_event_per_leaf_task() {
        let p = sample();
        let ics = export_at(&p, stamp());
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n") && ics.ends_with("END:VCALENDAR\r\n"));
        assert_eq!(ics.matches('\n').count(), ics.matches("\r\n").count(), "every line ends CRLF");
        for l in ics.trim_end_matches(CRLF).split(CRLF) { assert!(l.len() <= FOLD, "line is {} octets: {l:?}", l.len()); }
        let lines = unfold(&ics);
        for req in ["VERSION:2.0", "PRODID:-//PlanDeck//PlanDeck calendar export//EN", "CALSCALE:GREGORIAN", "METHOD:PUBLISH", "X-WR-CALNAME:Office Relocation"] { assert!(lines.iter().any(|l| l == req), "missing {req}"); }
        let (ev, leaves) = (events(&lines), p.tasks.iter().filter(|t| !t.summary).count());
        assert_eq!(ev.len(), leaves); assert!(leaves > 0);
        assert_eq!(ev.len(), lines.iter().filter(|l| *l == "BEGIN:VEVENT").count());
        for e in &ev { for req in ["UID:", "DTSTAMP:", "DTSTART", "SUMMARY:"] { assert!(e.iter().any(|l| l.starts_with(req)), "event misses {req}: {e:?}"); } }
        assert!(!ev.iter().any(|e| value(e, "SUMMARY:") == Some("Planning")));
        assert!(ev.iter().any(|e| value(e, "SUMMARY:") == Some("Define requirements")));
        let mut uids: Vec<&str> = ev.iter().filter_map(|e| value(e, "UID:")).collect();
        uids.sort_unstable(); uids.dedup();
        assert_eq!(uids.len(), ev.len(), "UIDs are unique");
    }

    #[test]
    fn uids_stay_when_the_plan_moves() {
        let uids = |p: &Project| -> Vec<String> { events(&unfold(&export_at(p, stamp()))).iter().filter_map(|e| value(e, "UID:").map(String::from)).collect() };
        let mut p = sample();
        let before = uids(&p);
        p.start += Duration::days(14); p.manager = "Someone else".into(); p.schedule();
        assert_eq!(uids(&p), before);
    }

    #[test] fn control_characters_are_left_out() { assert_eq!(esc("a\u{1}b\tc\u{7f}d\r\ne"), "ab\tcd\\ne"); }
}
