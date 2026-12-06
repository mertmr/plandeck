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

/// File text as UTF-8 or UTF-16 (Project XML can be saved either way).
fn decode_text(b: &[u8]) -> String {
    let utf16 = |big: bool, body: &[u8]| {
        let units: Vec<u16> = body.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    match b {
        [0xFF, 0xFE, rest @ ..] => utf16(false, rest),
        [0xFE, 0xFF, rest @ ..] => utf16(true, rest),
        [b'<', 0, ..] => utf16(false, b),
        [0, b'<', ..] => utf16(true, b),
        _ => String::from_utf8_lossy(b).to_string(),
    }
}

pub fn save_native(p: &Project, path: &Path) -> Result<(), String> {
    let s = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    crate::storage::write(path, s.as_bytes()).map_err(|e| format!("Couldn't save: {e}"))
}

/// Save as .mpp (or a .mpt template, which is the same format). With `base` (the .mpp file the
/// plan came from and the plan as it was read) the file is written into a copy of that file: in
/// place when only values changed, otherwise rebuilt from it so what PlanDeck doesn't show
/// (views, custom fields, settings) carries over. Otherwise it's a new Project 2010 file.
/// Returns what was done, in words.
pub fn save_mpp(
    p: &Project,
    path: &Path,
    base: Option<(&Path, &Project)>,
) -> Result<String, String> {
    match base {
        Some((src, base)) if crate::mppwrite::unsupported_changes(base, p).is_empty() => {
            crate::storage::read(src)
                .map_err(|e| format!("Couldn't copy the original .mpp file: {e}"))
                .and_then(|original| crate::mppwrite::write_mpp_bytes(original, base, p))
                .and_then(|(b, t, r)| {
                    crate::storage::write_replacing(path, &b)
                        .map(|_| (t, r))
                        .map_err(|e| format!("Couldn't save: {e}"))
                })
                .map(|(t, r)| match (t, r) {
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
            let from_original = base.map(|(src, base)| match crate::storage::read(src) {
                Ok(b) => build_mpp(Template::Original(&b, base), p),
                Err(e) => Err(BuildError::Template(e.to_string())),
            });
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
    base: Option<(&Path, &Project)>,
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
    crate::storage::write(path, crate::xmlio::write_mspdi(p).as_bytes()).map_err(|e| format!("Couldn't save: {e}"))
}

/// MPX, the exchange format of Project 98 and earlier. It can't hold everything a project has
/// (deadlines, task calendars, manual scheduling and material or cost resources are left out).
pub fn save_mpx(p: &Project, path: &Path) -> Result<(), String> {
    crate::storage::write(path, &crate::mpx::write_mpx_bytes(p)).map_err(|e| format!("Couldn't save: {e}"))
}

pub fn save_csv(p: &Project, path: &Path) -> Result<(), String> {
    crate::storage::write(path, crate::xmlio::write_csv(p).as_bytes()).map_err(|e| format!("Couldn't save: {e}"))
}

/// Export the tasks and milestones as a calendar file that Apple Calendar, Outlook and Google
/// Calendar can import.
pub fn save_ics(p: &Project, path: &Path) -> Result<(), String> {
    crate::storage::write(path, crate::ical::export(p).as_bytes()).map_err(|e| format!("Couldn't save: {e}"))
}

/// Text dump used for checking imports from the command line.
pub fn dump(p: &Project) -> String {
    let mut s = format!("Project: {} (start {}, source {})\n", p.name, p.start, p.source);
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
            p.pred_text(t),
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
mod decode_tests {
    #[test]
    fn utf16_project_xml() {
        let text = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><Project><Title>Ç</Title></Project>";
        let mut b = vec![0xFF, 0xFE];
        b.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
        assert_eq!(super::decode_text(&b), text);
    }
}

#[cfg(test)]
mod project_file_tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("plandeck-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn new_mpp_mpt_and_mpx_open() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        let bytes = crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p).unwrap();
        for ext in ["mpp", "mpt"] {
            let path = tmp(&format!("new.{ext}"));
            std::fs::write(&path, &bytes).unwrap();
            let q = open_any(&path).unwrap();
            std::fs::remove_file(&path).ok();
            assert_eq!(q.tasks.len(), p.tasks.len(), "{ext}");
            assert_eq!(q.resources.len(), p.resources.len(), "{ext}");
        }
        let path = tmp("new.mpx");
        save_mpx(&p, &path).unwrap();
        let q = open_any(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(q.tasks.len(), p.tasks.len());
        let names = |p: &Project| p.tasks.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&q), names(&p));
        assert_eq!(q.tasks.iter().map(|t| (t.start, t.finish)).collect::<Vec<_>>(), p.tasks.iter().map(|t| (t.start, t.finish)).collect::<Vec<_>>());
    }

    #[test]
    fn saving_by_extension_writes_a_calendar() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let path = tmp("plan.ics");
        assert_eq!(save_any(&p, &path, None).unwrap(), "iCalendar");
        let ics = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.contains("END:VCALENDAR\r\n"));
        assert!(ics.contains("SUMMARY:Define requirements"));
    }

    /// Exports of the sample plan, byte for byte. A change that alters them for a plan that doesn't
    /// use it (a new CSV column, a reordered element) shows up here; when that's intended, run
    /// `PLANDECK_UPDATE_GOLDEN=1 cargo test` and commit the files.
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
            ("sample.mpx", crate::mpx::write_mpx_bytes(&p)),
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
