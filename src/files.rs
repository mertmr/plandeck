//! Opening and saving project files in all supported formats.

use crate::model::{fmt_datetime, fmt_units, fmt_work, ConstraintType, Project, TaskType};
use std::path::Path;

pub const NATIVE_EXT: &str = "plandeck";

pub fn open_any(path: &Path) -> Result<Project, String> {
    let bytes = crate::storage::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Project".into());
    if bytes.len() >= 8 && bytes[..8] == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] {
        return crate::mpp::read_mpp(path);
    }
    let text = decode_text(&bytes);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with("MPX") {
        return crate::mpx::read_mpx_bytes(&bytes, &stem);
    }
    if trimmed.starts_with('{') {
        let mut p: Project = serde_json::from_str(trimmed).map_err(|e| format!("This project file is damaged: {e}"))?;
        p.normalize_levels();
        p.after_load();
        return Ok(p);
    }
    if trimmed.starts_with('<') {
        return crate::xmlio::read_mspdi(trimmed, &stem);
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "csv" || ext == "tsv" {
        return crate::csv::read_csv(&text, &stem);
    }
    if ext == "mpp" || ext == "mpt" {
        return Err(format!("This .{ext} file isn't in a format that can be read (it may be encrypted or damaged)."));
    }
    Err("This file type isn't supported. Open .mpp, .mpt, .mpx, project .xml, .csv or .plandeck files.".into())
}

/// File text as UTF-8 or UTF-16 (Project XML can be saved either way), or Windows-1252 when it
/// isn't valid UTF-8 (a CSV from Excel on Windows).
pub(crate) fn decode_text(b: &[u8]) -> String {
    let utf16 = |big: bool, body: &[u8]| {
        let units: Vec<u16> = body.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    match b {
        [0xFF, 0xFE, rest @ ..] => utf16(false, rest),
        [0xFE, 0xFF, rest @ ..] => utf16(true, rest),
        [b'<', 0, ..] => utf16(false, b),
        [0, b'<', ..] => utf16(true, b),
        _ => std::str::from_utf8(b).map(str::to_string).unwrap_or_else(|_| crate::mpx::decode_1252(b)),
    }
}

pub fn save_native(p: &Project, path: &Path) -> Result<(), String> {
    let s = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    crate::storage::write_replacing(path, s.as_bytes()).map_err(|e| format!("Couldn't save: {e}"))
}

/// A fingerprint of a file's bytes, to tell later whether the file has changed.
pub fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(bytes);
    h.finish()
}

/// The `fingerprint` of the file at `path` as it is now; None when it can't be read.
pub fn file_fingerprint(path: &Path) -> Option<u64> {
    crate::storage::read(path).ok().map(|b| fingerprint(&b))
}

/// Save as .mpp (or a .mpt template, which is the same format). With `base` (the .mpp file the
/// plan came from, the plan as it was read and the `fingerprint` of the file then) the file is
/// written into a copy of that file: in place when only values changed, otherwise rebuilt from
/// it so what PlanDeck doesn't show (views, custom fields, settings) carries over. Otherwise
/// it's a new Project 2010 file. Returns what was done, in words.
///
/// The changes are worked out against the plan as it was read, so when the file no longer has
/// the fingerprint it had then (it was changed elsewhere since) nothing is saved: its new
/// contents would be mixed with this plan. Without a fingerprint (None) this isn't checked,
/// for a plan that was just read.
pub fn save_mpp(
    p: &Project,
    path: &Path,
    base: Option<(&Path, &Project, Option<u64>)>,
) -> Result<String, String> {
    // an original that can't be read is reported: a new file in its place would drop what
    // PlanDeck doesn't show
    let original = match base.map(|(src, ..)| crate::storage::read(src)).transpose() {
        Ok(b) => b,
        Err(e) => return Err(format!("Couldn't read the original .mpp file to save into it: {e}")),
    };
    if let (Some((src, _, Some(was))), Some(now)) = (base, original.as_deref()) {
        if fingerprint(now) != was {
            let name = src.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!(
                "{name} was changed elsewhere since it was opened here, and this plan can't be saved into it without mixing those changes with yours. Open {name} again, or save this plan as a PlanDeck or Project XML (.xml) file."
            ));
        }
    }
    let base = base.map(|(src, b, _)| (src, b));
    // only files from Project 2010 or later are updated in place; older ones are rebuilt
    let in_place = original.as_deref().is_some_and(crate::mppwrite::is_project_2010_file);
    match base {
        Some((_, base)) if in_place && crate::mppwrite::unsupported_changes(base, p).is_empty() => {
            crate::mppwrite::write_mpp_bytes(original.unwrap_or_default(), base, p)
                .and_then(|(b, t, r)| {
                    crate::storage::write_replacing(path, &b)
                        .map(|_| (t, r))
                        .map_err(|e| format!("Couldn't save: {e}"))
                })
                .map(|(t, r)| match (t, r) {
                (0, 0) if base.name != p.name => "project name updated".to_string(),
                (0, 0) => "no changes to write".to_string(),
                (t, 0) => format!("{t} task{} updated", if t == 1 { "" } else { "s" }),
                (t, r) => format!(
                    "{t} task{} and {r} {} updated",
                    if t == 1 { "" } else { "s" },
                    if r == 1 { "resource" } else { "resources" }
                ),
            })
        }
        _ => {
            use crate::mppbuild::{build_mpp, BuildError, Template};
            let from_original = base.zip(original.as_deref()).map(|((_, base), b)| build_mpp(Template::Original(b, base), p));
            let (bytes, note) = match from_original {
                Some(Ok(b)) => (Ok(b), "rebuilt from the original file"),
                // an original that can't be rebuilt (from before Project 2010, or a layout PlanDeck
                // can't write) gives way to a new file; any other failure is reported, since a new
                // file would leave out what PlanDeck doesn't show
                Some(Err(BuildError::Template(_))) => (
                    build_mpp(Template::Seed, p).map_err(String::from),
                    "written as a new Project 2010 file",
                ),
                Some(Err(e)) => (Err(e.to_string()), ""),
                None => (
                    build_mpp(Template::Seed, p).map_err(String::from),
                    "new file",
                ),
            };
            bytes
                .and_then(|b| {
                    crate::storage::write_replacing(path, &b)
                        .map_err(|e| format!("Couldn't save: {e}"))
                })
                .map(|_| note.to_string())
        }
    }
}

/// Save in the format the file name asks for (.mpp, .mpt, .xml, .mpx, .csv, .ics or
/// .plandeck). `base` is as for `save_mpp`.
pub fn save_any(
    p: &Project,
    path: &Path,
    base: Option<(&Path, &Project, Option<u64>)>,
) -> Result<String, String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mpp" | "mpt" => save_mpp(p, path, base),
        "xml" => save_xml(p, path).map(|_| "Project XML".into()),
        "mpx" => save_mpx(p, path).map(|_| "MPX".into()),
        "csv" => save_csv(p, path).map(|_| "CSV".into()),
        "ics" => save_ics(p, path).map(|_| "iCalendar".into()),
        _ => save_native(p, path).map(|_| "PlanDeck file".into()),
    }
}

pub fn save_xml(p: &Project, path: &Path) -> Result<(), String> {
    crate::storage::write_replacing(path, crate::xmlio::write_mspdi(p).as_bytes()).map_err(|e| format!("Couldn't save: {e}"))
}

/// MPX, the exchange format of Project 98 and earlier. It can't hold everything a project has
/// (deadlines, task calendars, manual scheduling and material or cost resources are left out),
/// and a plan with characters its code pages lack isn't saved (the error says which).
pub fn save_mpx(p: &Project, path: &Path) -> Result<(), String> {
    let bytes = crate::mpx::write_mpx_bytes(p)?;
    crate::storage::write_replacing(path, &bytes).map_err(|e| format!("Couldn't save: {e}"))
}

pub fn save_csv(p: &Project, path: &Path) -> Result<(), String> {
    crate::storage::write_replacing(path, crate::xmlio::write_csv(p).as_bytes()).map_err(|e| format!("Couldn't save: {e}"))
}

/// Export the tasks and milestones as a calendar file that Apple Calendar, Outlook and Google
/// Calendar can import.
pub fn save_ics(p: &Project, path: &Path) -> Result<(), String> {
    crate::storage::write_replacing(path, crate::ical::export(p).as_bytes()).map_err(|e| format!("Couldn't save: {e}"))
}

/// Text dump used for checking imports from the command line.
pub fn dump(p: &Project) -> String {
    let mut s = format!("Project: {} (start {}, source {})\n", p.name, p.start, p.source);
    let rows = p.rows_by_uid();
    for (i, t) in p.tasks.iter().enumerate() {
        s.push_str(&format!(
            "{:>3} uid={:<4} L{} {:<40} {:>10} {} -> {} pct={} preds=[{}] res=[{}]{}\n",
            i + 1,
            t.uid,
            t.level,
            format!("{}{}", "  ".repeat(t.level as usize - 1), t.name),
            p.fmt_dur(t.duration),
            t.start.format("%Y-%m-%d %H:%M"),
            t.finish.format("%Y-%m-%d %H:%M"),
            t.percent,
            p.pred_text_in(t, &rows),
            p.resource_names(t),
            if t.summary { " [summary]" } else { "" }
        ));
        let mut extra = vec![];
        if t.constraint_type != ConstraintType::Asap {
            extra.push(format!("{} {}", t.constraint_type.label(), t.constraint.map(fmt_datetime).unwrap_or_default()));
        }
        if let Some(d) = t.deadline {
            extra.push(format!("deadline {}", fmt_datetime(d)));
        }
        if t.actual_start.is_some() || t.actual_finish.is_some() {
            extra.push(format!("actual {} -> {}", t.actual_start.map(fmt_datetime).unwrap_or("NA".into()), t.actual_finish.map(fmt_datetime).unwrap_or("NA".into())));
        }
        if t.task_type != TaskType::FixedUnits || t.effort_driven {
            extra.push(format!("{}{}", t.task_type.label(), if t.effort_driven { ", effort driven" } else { "" }));
        }
        if let Some(c) = t.calendar {
            extra.push(format!("calendar {c}{}", if t.ignore_resource_calendar { " (ignores resources)" } else { "" }));
        }
        if t.priority != 500 {
            extra.push(format!("priority {}", t.priority));
        }
        if !t.assignments.is_empty() {
            extra.push(format!("work {}", t.assignments.iter().map(|a| fmt_work(a.work)).collect::<Vec<_>>().join("+")));
        }
        if !extra.is_empty() {
            s.push_str(&format!("      {}\n", extra.join("; ")));
        }
    }
    for (k, f) in p.custom_fields.iter().enumerate() {
        let vals: Vec<String> = p.tasks.iter().enumerate().map(|(i, _)| p.custom_value(i, k).to_string()).filter(|v| !v.is_empty()).collect();
        s.push_str(&format!("Custom field {} ({}): {}\n", f.name, f.field, vals.join(" | ")));
    }
    for r in &p.resources {
        s.push_str(&format!(
            "Resource {} {} ({}) group={} {} max={} rate={} per-use={} calendar={:?}\n",
            r.uid,
            r.name,
            r.initials,
            r.group,
            r.kind.label(),
            fmt_units(r.max_units),
            r.rate,
            r.cost_per_use,
            r.calendar
        ));
    }
    s.push_str(&format!("Calendar {} ({} min/day, {} min/week, {} days/month)\n", p.calendar_uid, p.minutes_per_day, p.minutes_per_week, p.days_per_month));
    for c in &p.calendars {
        let week: Vec<String> = c.week.iter().map(|w| match w {
            None => "base".into(),
            Some(v) if v.is_empty() => "off".into(),
            Some(v) => crate::calendar::fmt_periods(v),
        }).collect();
        s.push_str(&format!("  cal {} '{}' base={:?} [{}]\n", c.uid, c.name, c.base, week.join(" | ")));
        for e in &c.exceptions {
            s.push_str(&format!("    {} {} -> {} {}\n", e.name, e.from, e.to, if e.working() { crate::calendar::fmt_periods(&e.periods) } else { "off".into() }));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_and_tsv_files_open_as_projects() {
        let dir = std::env::temp_dir();
        let csv = dir.join(format!("plandeck_open_{}.csv", std::process::id()));
        std::fs::write(&csv, "Task Name,Duration,Owner\nDesign,2 days,Alex\nBuild,3 days,Sam\n").unwrap();
        let p = open_any(&csv).unwrap();
        std::fs::remove_file(&csv).ok();
        assert_eq!(p.tasks.len(), 2);
        assert_eq!(p.tasks[0].name, "Design");
        assert_eq!(p.tasks[0].duration, 2 * crate::model::DAY_MIN);
        assert_eq!(p.resources[0].name, "Alex");

        let tsv = dir.join(format!("plandeck_open_{}.tsv", std::process::id()));
        std::fs::write(&tsv, "Task\tDuration\nDesign\t2 days\n").unwrap();
        let p = open_any(&tsv).unwrap();
        std::fs::remove_file(&tsv).ok();
        assert_eq!(p.tasks[0].name, "Design");
    }

    #[test]
    fn mpx_files_with_a_blank_line_or_utf16_open() {
        let text = crate::mpx::write_mpx(&Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap()));
        let dir = std::env::temp_dir();
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
        for (k, bytes) in [format!("\r\n{text}").into_bytes(), format!("\u{feff} {text}").into_bytes(), utf16].into_iter().enumerate() {
            let path = dir.join(format!("plandeck_mpx_{}_{k}.mpx", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            let p = open_any(&path);
            std::fs::remove_file(&path).ok();
            assert_eq!(p.map(|p| p.source), Ok("MPX".to_string()), "file {k}");
        }
    }

    #[test]
    fn an_mpp_changed_since_it_was_read_is_not_saved_into() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let dir = std::env::temp_dir();
        let src = dir.join(format!("plandeck_changed_{}.mpp", std::process::id()));
        let out = dir.join(format!("plandeck_changed_out_{}.mpp", std::process::id()));
        std::fs::write(&src, b"as it is now").unwrap();
        let e = save_mpp(&p, &out, Some((&src, &p, Some(fingerprint(b"as it was read")))));
        std::fs::remove_file(&src).ok();
        assert!(e.unwrap_err().contains("changed elsewhere"));
        assert!(!out.exists());
    }

    #[test]
    fn native_and_xml_roundtrip() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let dir = std::env::temp_dir();
        let a = dir.join("plandeck_rt.plandeck");
        let b = dir.join("plandeck_rt.xml");
        save_native(&p, &a).unwrap();
        save_xml(&p, &b).unwrap();
        let pa = open_any(&a).unwrap();
        let pb = open_any(&b).unwrap();
        let body = |s: String| s.lines().skip(1).map(|l| l.to_string()).collect::<Vec<_>>();
        assert_eq!(body(dump(&p)), body(dump(&pa)));
        assert_eq!(body(dump(&p)), body(dump(&pb)));
    }
}

#[cfg(test)]
mod project_file_tests {
    use super::*;

    #[test]
    fn exports_match_the_golden_files() {
        let mut p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        p.schedule();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden");
        let update = std::env::var_os("PLANDECK_UPDATE_GOLDEN").is_some();
        let mut changed = vec![];
        let stamp = chrono::DateTime::from_timestamp(1_767_225_600, 0).unwrap();
        for (name, bytes) in [
            ("sample.csv", crate::xmlio::write_csv(&p).into_bytes()),
            ("sample.xml", crate::xmlio::write_mspdi(&p).into_bytes()),
            ("sample.mpx", crate::mpx::write_mpx_bytes(&p).unwrap()),
            ("sample.ics", crate::ical::export_at(&p, stamp).into_bytes()),
        ] {
            let path = dir.join(name);
            if update {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &bytes).unwrap();
            } else if std::fs::read(&path).ok().as_deref() != Some(&bytes[..]) {
                changed.push(name);
            }
        }
        assert!(changed.is_empty(), "exports differ from tests/fixtures/golden {changed:?}; if that's intended, run PLANDECK_UPDATE_GOLDEN=1 cargo test and commit them");
    }
}
