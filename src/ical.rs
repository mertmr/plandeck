//! iCalendar (.ics) export: the plan's tasks and milestones as events in Apple Calendar,
//! Outlook, Google Calendar and anything else that reads RFC 5545.
//!
//! Times are written as floating local times, without a time zone: a task that starts at 9:00
//! in the plan shows at 9:00 in every calendar, wherever the person opening it is. Milestones
//! become all-day events on their finish date. Event UIDs are built from the project and the
//! task's UID, so importing a newer copy of the same plan updates its events instead of
//! duplicating them.

use crate::model::{fmt_datetime, Project};
use chrono::{DateTime, Duration, NaiveDate, Utc};

const CRLF: &str = "\r\n";
/// Content lines are folded at 75 octets, as RFC 5545 section 3.1 asks.
const FOLD: usize = 75;

/// The plan as an iCalendar file.
pub fn export(p: &Project) -> String {
    export_at(p, Utc::now())
}

/// The plan as an iCalendar file with a fixed `DTSTAMP`, for reproducible exports and tests.
pub fn export_at(p: &Project, stamp: DateTime<Utc>) -> String {
    let mut out = String::new();
    let name = esc(&p.name);
    line(&mut out, "BEGIN:VCALENDAR");
    line(&mut out, "VERSION:2.0");
    line(&mut out, "PRODID:-//PlanDeck//PlanDeck calendar export//EN");
    line(&mut out, "CALSCALE:GREGORIAN");
    line(&mut out, "METHOD:PUBLISH");
    line(&mut out, &format!("X-WR-CALNAME:{name}"));
    line(&mut out, "X-WR-CALDESC:Tasks and milestones exported from PlanDeck");
    line(&mut out, &format!("NAME:{name}"));

    let stamp = stamp.format("%Y%m%dT%H%M%SZ").to_string();
    let parents = p.parents();
    let wbs = p.wbs_numbers();
    let tag = project_tag(p);
    for (i, t) in p.tasks.iter().enumerate() {
        if t.summary {
            continue;
        }
        line(&mut out, "BEGIN:VEVENT");
        line(&mut out, &format!("UID:{tag:016x}-task-{}@plandeck", t.uid));
        line(&mut out, &format!("DTSTAMP:{stamp}"));
        if t.is_milestone() {
            let day = t.finish.date();
            line(&mut out, &format!("DTSTART;VALUE=DATE:{}", day.format("%Y%m%d")));
            line(&mut out, &format!("DTEND;VALUE=DATE:{}", next_day(day).format("%Y%m%d")));
        } else {
            let end = t.finish.max(t.start + Duration::minutes(30));
            line(&mut out, &format!("DTSTART:{}", t.start.format("%Y%m%dT%H%M%S")));
            line(&mut out, &format!("DTEND:{}", end.format("%Y%m%dT%H%M%S")));
        }
        line(&mut out, &format!("SUMMARY:{}", esc(&t.name)));

        let mut facts: Vec<String> = Vec::new();
        if t.is_milestone() {
            facts.push("Milestone".into());
        }
        if let Some(n) = wbs.get(i).filter(|n| !n.is_empty()) {
            facts.push(format!("WBS {n}"));
        }
        if !t.assignments.is_empty() {
            facts.push(format!("Assigned to: {}", p.resource_names(t)));
        }
        if !t.is_milestone() {
            facts.push(p.fmt_dur(t.duration));
        }
        facts.push(format!("{}% complete", t.percent));
        if let Some(pi) = parents[i] {
            facts.push(format!("Phase: {}", p.tasks[pi].name));
        }
        if let Some(d) = t.deadline {
            facts.push(format!("Deadline: {}", fmt_datetime(d)));
        }
        let mut description = facts.join("\n");
        if !t.notes.trim().is_empty() {
            if !description.is_empty() {
                description.push_str("\n\n");
            }
            description.push_str(t.notes.trim());
        }
        if !description.is_empty() {
            line(&mut out, &format!("DESCRIPTION:{}", esc(&description)));
        }

        // The project, then the phase, so a calendar can filter to either. Categories are a
        // comma-separated list: the commas between them stay, commas inside a name are escaped.
        let mut categories: Vec<&str> = Vec::new();
        if !p.name.trim().is_empty() {
            categories.push(p.name.as_str());
        }
        if let Some(pi) = parents[i].filter(|&pi| !p.tasks[pi].name.trim().is_empty()) {
            categories.push(p.tasks[pi].name.as_str());
        }
        if !categories.is_empty() {
            line(&mut out, &format!("CATEGORIES:{}", categories.iter().map(|c| esc(c)).collect::<Vec<_>>().join(",")));
        }
        // A plan is not a set of appointments: keep it from marking the day busy.
        line(&mut out, "TRANSP:TRANSPARENT");
        line(&mut out, "STATUS:CONFIRMED");
        line(&mut out, "END:VEVENT");
    }
    line(&mut out, "END:VCALENDAR");
    out
}

fn next_day(d: NaiveDate) -> NaiveDate {
    d.succ_opt().unwrap_or_else(|| d + Duration::days(1))
}

/// A stable fingerprint of the plan, so each project's events get their own UIDs.
fn project_tag(p: &Project) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    fn mix(h: u64, bytes: &[u8]) -> u64 {
        bytes.iter().fold(h, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    }
    let h = mix(OFFSET, p.name.as_bytes());
    let h = mix(h ^ 0xff, p.manager.as_bytes());
    mix(h ^ 0xfe, p.start.format("%Y-%m-%d").to_string().as_bytes())
}

/// Escape a text value as RFC 5545 section 3.3.11 asks, and write it as real UTF-8 (UTF-8 is
/// the default charset of iCalendar, so names in any language come through unchanged).
fn esc(s: &str) -> String {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out
}

/// Append one content line, folded at 75 octets. Folding never splits a UTF-8 character, and
/// continuation lines start with one space, which counts toward the limit.
fn line(out: &mut String, s: &str) {
    let mut start = 0;
    let mut limit = FOLD;
    loop {
        let mut end = start;
        let mut used = 0;
        for (i, c) in s[start..].char_indices() {
            let n = c.len_utf8();
            if used + n > limit {
                break;
            }
            used += n;
            end = start + i + n;
        }
        if end == start && start < s.len() {
            // One character larger than the limit; UTF-8 makes this impossible, but never loop.
            end = s[start..].chars().next().map(|c| start + c.len_utf8()).unwrap_or(s.len());
        }
        out.push_str(&s[start..end]);
        out.push_str(CRLF);
        start = end;
        if start >= s.len() {
            break;
        }
        out.push(' ');
        limit = FOLD - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Task, DAY_MIN};

    fn sample() -> Project {
        Project::sample(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap())
    }

    fn stamp() -> DateTime<Utc> {
        DateTime::from_timestamp(1_767_225_600, 0).unwrap()
    }

    /// Undo RFC 5545 folding, giving one string per content line.
    fn unfold(ics: &str) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for physical in ics.split("\r\n") {
            if physical.is_empty() {
                continue;
            }
            match physical.strip_prefix(' ') {
                Some(rest) => out.last_mut().expect("continuation without a line").push_str(rest),
                None => out.push(physical.to_string()),
            }
        }
        out
    }

    fn events(lines: &[String]) -> Vec<Vec<String>> {
        let mut out = vec![];
        let mut current: Option<Vec<String>> = None;
        for l in lines {
            match l.as_str() {
                "BEGIN:VEVENT" => current = Some(vec![]),
                "END:VEVENT" => out.extend(current.take()),
                _ => {
                    if let Some(c) = current.as_mut() {
                        c.push(l.clone());
                    }
                }
            }
        }
        out
    }

    fn value<'a>(event: &'a [String], key: &str) -> Option<&'a str> {
        event.iter().find_map(|l| l.strip_prefix(key))
    }

    fn summary(event: &[String]) -> Option<&str> {
        value(event, "SUMMARY:")
    }

    #[test]
    fn a_valid_calendar_with_one_event_per_leaf_task() {
        let p = sample();
        let ics = export_at(&p, stamp());
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.ends_with("END:VCALENDAR\r\n"));
        assert_eq!(ics.matches('\n').count(), ics.matches("\r\n").count(), "every line ends CRLF");
        for physical in ics.trim_end_matches("\r\n").split("\r\n") {
            assert!(physical.len() <= FOLD, "line is {} octets: {physical:?}", physical.len());
        }
        let lines = unfold(&ics);
        for required in [
            "VERSION:2.0",
            "PRODID:-//PlanDeck//PlanDeck calendar export//EN",
            "CALSCALE:GREGORIAN",
            "METHOD:PUBLISH",
            "X-WR-CALNAME:Office Relocation",
        ] {
            assert!(lines.iter().any(|l| l == required), "missing {required}");
        }
        let events = events(&lines);
        let leaves = p.tasks.iter().filter(|t| !t.summary).count();
        assert_eq!(events.len(), leaves);
        assert!(leaves > 0);
        assert_eq!(events.len(), lines.iter().filter(|l| *l == "BEGIN:VEVENT").count());
        for e in &events {
            for required in ["UID:", "DTSTAMP:", "DTSTART", "SUMMARY:"] {
                assert!(e.iter().any(|l| l.starts_with(required)), "event misses {required}: {e:?}");
            }
        }
        // Summary rows are outline structure, not calendar events.
        assert!(!events.iter().any(|e| summary(e) == Some("Planning")));
        assert!(events.iter().any(|e| summary(e) == Some("Define requirements")));
        let mut uids: Vec<&str> = events.iter().filter_map(|e| value(e, "UID:")).collect();
        uids.sort_unstable();
        uids.dedup();
        assert_eq!(uids.len(), events.len(), "UIDs are unique");
    }

    #[test]
    fn milestones_are_all_day_events() {
        let p = sample();
        let lines = unfold(&export_at(&p, stamp()));
        let events = events(&lines);
        let lease = events.iter().find(|e| summary(e) == Some("Sign lease")).expect("milestone event");
        assert!(lease.iter().any(|l| l.starts_with("DTSTART;VALUE=DATE:20261125")), "{lease:?}");
        assert!(lease.iter().any(|l| l.starts_with("DTEND;VALUE=DATE:20261126")), "{lease:?}");
        assert!(value(lease, "DESCRIPTION:").is_some_and(|d| d.contains("Milestone")));
        // A normal task keeps its working hours.
        let requirements = events.iter().find(|e| summary(e) == Some("Define requirements")).unwrap();
        assert!(requirements.iter().any(|l| l == "DTSTART:20261116T080000"), "{requirements:?}");
        assert!(requirements.iter().any(|l| l == "DTEND:20261118T170000"), "{requirements:?}");
    }

    #[test]
    fn events_carry_people_progress_notes_and_deadlines() {
        let p = sample();
        let lines = unfold(&export_at(&p, stamp()));
        let events = events(&lines);
        let seating = events.iter().find(|e| summary(e) == Some("Floor plan and seating")).unwrap();
        let description = value(seating, "DESCRIPTION:").expect("description");
        assert!(description.contains("Assigned to: Sam Rivera"), "{description}");
        assert!(description.contains("60% complete"), "{description}");
        assert!(description.contains("Phase: Preparation"), "{description}");
        assert!(
            description.contains("Confirm seating with each team lead before ordering furniture."),
            "{description}"
        );
        // The deadline on the last task is written for people as well as machines.
        let done = events.iter().find(|e| summary(e) == Some("Move complete")).unwrap();
        assert!(
            value(done, "DESCRIPTION:").is_some_and(|d| d.contains("Deadline: Thu 31 Dec 2026 17:00")),
            "{:?}",
            value(done, "DESCRIPTION:")
        );
    }

    #[test]
    fn text_is_escaped_and_folded_without_splitting_characters() {
        let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap());
        p.name = "Büro, Umzug; Probe\\eins".into();
        let mut t = Task::new(p.next_uid, "", 2 * DAY_MIN);
        t.name = format!("Prüfen, planen; verschieben\\{} — {}", "Ş".repeat(40), "a very long task name with ünïcode");
        p.next_uid += 1;
        p.tasks.push(t);
        p.schedule();
        let ics = export_at(&p, stamp());
        for physical in ics.trim_end_matches("\r\n").split("\r\n") {
            assert!(physical.len() <= FOLD, "line is {} octets: {physical:?}", physical.len());
            assert!(physical.is_char_boundary(physical.len()), "fold split a character");
        }
        let lines = unfold(&ics);
        let expected = format!("SUMMARY:{}", esc(&p.tasks[0].name));
        assert!(lines.contains(&expected), "{lines:?}");
        assert!(lines.iter().any(|l| l == "X-WR-CALNAME:Büro\\, Umzug\\; Probe\\\\eins"));
        assert_eq!(lines.iter().filter(|l| l.as_str() == expected).count(), 1);
    }

    #[test]
    fn uids_are_stable_for_updates_and_different_between_plans() {
        let mut p = sample();
        let first = unfold(&export_at(&p, stamp()));
        let second = unfold(&export_at(&p, stamp()));
        let uids = |lines: &[String]| -> Vec<String> {
            events(lines).iter().filter_map(|e| value(e, "UID:").map(|s| s.to_string())).collect()
        };
        assert_eq!(uids(&first), uids(&second));
        assert!(uids(&first).iter().all(|u| u.ends_with("@plandeck")));
        p.name = "Another plan".into();
        let renamed = unfold(&export_at(&p, stamp()));
        assert_ne!(uids(&first), uids(&renamed));
        p.name = "Office Relocation".into();
        p.start -= Duration::days(7);
        let moved = unfold(&export_at(&p, stamp()));
        assert_ne!(uids(&first), uids(&moved));
    }

    #[test]
    fn an_empty_plan_is_a_valid_empty_calendar() {
        let p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap());
        let ics = export_at(&p, stamp());
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.ends_with("END:VCALENDAR\r\n"));
        assert!(!ics.contains("BEGIN:VEVENT"));
    }
}
