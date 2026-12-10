//! Opening and saving project files in all supported formats.

use crate::model::{fmt_datetime, fmt_units, fmt_work, ConstraintType, Project, TaskType};
use std::fmt::Write as _;
use std::path::Path;

pub const NATIVE_EXT: &str = "plandeck";

pub fn open_any(path: &Path) -> Result<Project, String> {
    let bytes = crate::storage::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Project".into());
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) { return crate::mpp::read_mpp_bytes(bytes, &stem); }
    let text = decode_text(&bytes);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with("MPX") { return crate::mpx::read_mpx_bytes(&bytes, &stem); }
    if trimmed.starts_with('{') { return Project::from_json_bytes(trimmed.as_bytes()).map_err(|e| e.replace("Invalid PlanDeck file:", "This project file is damaged:")); }
    if trimmed.starts_with('<') { return crate::xmlio::read_mspdi(trimmed, &stem); }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "csv" | "tsv") { return crate::csv::read_csv(&text, &stem); }
    if matches!(ext.as_str(), "mpp" | "mpt") { return Err(format!("This .{ext} file isn't in a format that can be read (it may be encrypted or damaged).")); }
    Err("This file type isn't supported. Open .mpp, .mpt, .mpx, project .xml, .csv or .plandeck files.".into())
}

pub(crate) fn decode_text(b: &[u8]) -> String {
    let utf16 = |big: bool, body: &[u8]| {
        let u: Vec<u16> = body.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&u)
    };
    match b {
        [0xFF, 0xFE, rest @ ..] => utf16(false, rest),
        [0xFE, 0xFF, rest @ ..] => utf16(true, rest),
        [b'<', 0, ..] => utf16(false, b),
        [0, b'<', ..] => utf16(true, b),
        _ => std::str::from_utf8(b).map(str::to_string).unwrap_or_else(|_| crate::mpx::decode_1252(b)),
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::storage::write_replacing(path, bytes).map_err(|e| format!("Couldn't save: {e}"))
}

pub fn save_native(p: &Project, path: &Path) -> Result<(), String> {
    write_file(path, serde_json::to_string_pretty(p).map_err(|e| e.to_string())?.as_bytes())
}
pub fn save_xml(p: &Project, path: &Path) -> Result<(), String> { write_file(path, crate::xmlio::write_mspdi(p).as_bytes()) }
pub fn save_mpx(p: &Project, path: &Path) -> Result<(), String> { write_file(path, &crate::mpx::write_mpx_bytes(p)?) }
pub fn save_csv(p: &Project, path: &Path) -> Result<(), String> { write_file(path, crate::xmlio::write_csv(p).as_bytes()) }
pub fn save_ics(p: &Project, path: &Path) -> Result<(), String> { write_file(path, crate::ical::export(p).as_bytes()) }

pub fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(bytes);
    h.finish()
}
pub fn file_fingerprint(path: &Path) -> Option<u64> { crate::storage::read(path).ok().map(|b| fingerprint(&b)) }

pub fn save_mpp(p: &Project, path: &Path, base: Option<(&Path, &Project, Option<u64>)>) -> Result<String, String> {
    let original = base.map(|(src, ..)| crate::storage::read(src)).transpose()
        .map_err(|e| format!("Couldn't read the original .mpp file to save into it: {e}"))?;
    if let (Some((src, _, Some(was))), Some(now)) = (base, original.as_deref()) {
        if fingerprint(now) != was {
            let name = src.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!("{name} was changed elsewhere since it was opened here, and this plan can't be saved into it without mixing those changes with yours. Open {name} again, or save this plan as a PlanDeck or Project XML (.xml) file."));
        }
    }
    let in_place = original.as_deref().is_some_and(crate::mppwrite::is_project_2010_file);
    if let Some((_, b, _)) = base.filter(|(_, b, _)| in_place && crate::mppwrite::unsupported_changes(b, p).is_empty()) {
        let (bytes, t, r) = crate::mppwrite::write_mpp_bytes(original.unwrap_or_default(), b, p)?;
        write_file(path, &bytes)?;
        return Ok(match (t, r) {
            (0, 0) if b.name != p.name => "project name updated".into(),
            (0, 0) => "no changes to write".into(),
            (t, 0) => format!("{t} task{} updated", if t == 1 { "" } else { "s" }),
            (t, r) => format!("{t} task{} and {r} resource{} updated", if t == 1 { "" } else { "s" }, if r == 1 { "" } else { "s" }),
        });
    }
    use crate::mppbuild::{build_mpp, BuildError, Template};
    let (bytes, note) = match base.zip(original.as_deref()).map(|((_, b, _), orig)| build_mpp(Template::Original(orig, b), p)) {
        Some(Ok(b)) => (Ok(b), "rebuilt from the original file"),
        Some(Err(BuildError::Template(_))) => (build_mpp(Template::Seed, p).map_err(String::from), "written as a new Project 2010 file"),
        Some(Err(e)) => (Err(e.to_string()), ""),
        None => (build_mpp(Template::Seed, p).map_err(String::from), "new file"),
    };
    write_file(path, &bytes?)?;
    Ok(note.into())
}

pub fn save_any(p: &Project, path: &Path, base: Option<(&Path, &Project, Option<u64>)>) -> Result<String, String> {
    match path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
        "mpp" | "mpt" => save_mpp(p, path, base),
        "xml" => save_xml(p, path).map(|_| "Project XML".into()),
        "mpx" => save_mpx(p, path).map(|_| "MPX".into()),
        "csv" => save_csv(p, path).map(|_| "CSV".into()),
        "ics" => save_ics(p, path).map(|_| "iCalendar".into()),
        _ => save_native(p, path).map(|_| "PlanDeck file".into()),
    }
}

pub fn dump(p: &Project) -> String {
    let mut s = format!("Project: {} (start {}, source {})\n", p.name, p.start, p.source);
    let rows = p.rows_by_uid();
    for (i, t) in p.tasks.iter().enumerate() {
        let _ = writeln!(s, "{:>3} uid={:<4} L{} {:<40} {:>10} {} -> {} pct={} preds=[{}] res=[{}]{}",
            i + 1, t.uid, t.level, format!("{}{}", "  ".repeat(t.level as usize - 1), t.name), p.fmt_dur(t.duration),
            t.start.format("%Y-%m-%d %H:%M"), t.finish.format("%Y-%m-%d %H:%M"), t.percent,
            p.pred_text_in(t, &rows), p.resource_names(t), if t.summary { " [summary]" } else { "" });
        let mut extra = vec![];
        if t.constraint_type != ConstraintType::Asap { extra.push(format!("{} {}", t.constraint_type.label(), t.constraint.map(fmt_datetime).unwrap_or_default())); }
        if let Some(d) = t.deadline { extra.push(format!("deadline {}", fmt_datetime(d))); }
        if t.actual_start.is_some() || t.actual_finish.is_some() {
            extra.push(format!("actual {} -> {}", t.actual_start.map(fmt_datetime).unwrap_or("NA".into()), t.actual_finish.map(fmt_datetime).unwrap_or("NA".into())));
        }
        if t.task_type != TaskType::FixedUnits || t.effort_driven {
            extra.push(format!("{}{}", t.task_type.label(), if t.effort_driven { ", effort driven" } else { "" }));
        }
        if let Some(c) = t.calendar { extra.push(format!("calendar {c}{}", if t.ignore_resource_calendar { " (ignores resources)" } else { "" })); }
        if t.priority != 500 { extra.push(format!("priority {}", t.priority)); }
        if !t.assignments.is_empty() { extra.push(format!("work {}", t.assignments.iter().map(|a| fmt_work(a.work)).collect::<Vec<_>>().join("+"))); }
        if !extra.is_empty() { let _ = writeln!(s, "      {}", extra.join("; ")); }
    }
    for (k, f) in p.custom_fields.iter().enumerate() {
        let vals: Vec<_> = (0..p.tasks.len()).map(|i| p.custom_value(i, k)).filter(|v| !v.is_empty()).collect();
        let _ = writeln!(s, "Custom field {} ({}): {}", f.name, f.field, vals.join(" | "));
    }
    for r in &p.resources {
        let _ = writeln!(s, "Resource {} {} ({}) group={} {} max={} rate={} per-use={} calendar={:?}",
            r.uid, r.name, r.initials, r.group, r.kind.label(), fmt_units(r.max_units), r.rate, r.cost_per_use, r.calendar);
    }
    let _ = writeln!(s, "Calendar {} ({} min/day, {} min/week, {} days/month)", p.calendar_uid, p.minutes_per_day, p.minutes_per_week, p.days_per_month);
    for c in &p.calendars {
        let week: Vec<String> = c.week.iter().map(|w| match w { None => "base".into(), Some(v) if v.is_empty() => "off".into(), Some(v) => crate::calendar::fmt_periods(v) }).collect();
        let _ = writeln!(s, "  cal {} '{}' base={:?} [{}]", c.uid, c.name, c.base, week.join(" | "));
        for e in &c.exceptions {
            let _ = writeln!(s, "    {} {} -> {} {}", e.name, e.from, e.to, if e.working() { crate::calendar::fmt_periods(&e.periods) } else { "off".into() });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(name: &str) -> std::path::PathBuf { std::env::temp_dir().join(format!("plandeck_{}_{name}", std::process::id())) }
    fn sample() -> Project { Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap()) }

    #[test]
    fn csv_and_tsv_files_open_as_projects() {
        let (csv, tsv) = (tmp("open.csv"), tmp("open.tsv"));
        std::fs::write(&csv, "Task Name,Duration,Owner\nDesign,2 days,Alex\nBuild,3 days,Sam\n").unwrap();
        let p = open_any(&csv).unwrap();
        std::fs::remove_file(&csv).ok();
        assert_eq!((p.tasks.len(), p.tasks[0].name.as_str(), p.tasks[0].duration, p.resources[0].name.as_str()), (2, "Design", 2 * crate::model::DAY_MIN, "Alex"));
        std::fs::write(&tsv, "Task\tDuration\nDesign\t2 days\n").unwrap();
        assert_eq!(open_any(&tsv).unwrap().tasks[0].name, "Design");
        std::fs::remove_file(&tsv).ok();
    }

    #[test]
    fn mpx_files_with_a_blank_line_or_utf16_open() {
        let text = crate::mpx::write_mpx(&sample());
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        for (k, bytes) in [format!("\r\n{text}").into_bytes(), format!("\u{feff} {text}").into_bytes(), utf16].into_iter().enumerate() {
            let path = tmp(&format!("mpx_{k}.mpx"));
            std::fs::write(&path, bytes).unwrap();
            let res = open_any(&path);
            std::fs::remove_file(&path).ok();
            assert_eq!(res.map(|p| p.source), Ok("MPX".to_string()), "file {k}");
        }
    }

    #[test]
    fn an_mpp_changed_since_it_was_read_is_not_saved_into() {
        let (p, src, out) = (sample(), tmp("changed.mpp"), tmp("changed_out.mpp"));
        std::fs::write(&src, b"as it is now").unwrap();
        let e = save_mpp(&p, &out, Some((&src, &p, Some(fingerprint(b"as it was read")))));
        std::fs::remove_file(&src).ok();
        assert!(e.unwrap_err().contains("changed elsewhere") && !out.exists());
    }

    #[test]
    fn native_and_xml_roundtrip() {
        let (p, a, b) = (sample(), tmp("rt.plandeck"), tmp("rt.xml"));
        save_native(&p, &a).unwrap(); save_xml(&p, &b).unwrap();
        let body = |s: String| s.lines().skip(1).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(body(dump(&p)), body(dump(&open_any(&a).unwrap())));
        assert_eq!(body(dump(&p)), body(dump(&open_any(&b).unwrap())));
        let _ = std::fs::remove_file(&a); let _ = std::fs::remove_file(&b);
    }

    #[test]
    fn exports_match_the_golden_files() {
        let mut p = sample();
        p.schedule();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden");
        let update = std::env::var_os("PLANDECK_UPDATE_GOLDEN").is_some();
        let stamp = chrono::DateTime::from_timestamp(1_767_225_600, 0).unwrap();
        let mut changed = vec![];
        for (name, bytes) in [
            ("sample.csv", crate::xmlio::write_csv(&p).into_bytes()),
            ("sample.xml", crate::xmlio::write_mspdi(&p).into_bytes()),
            ("sample.mpx", crate::mpx::write_mpx_bytes(&p).unwrap()),
            ("sample.ics", crate::ical::export_at(&p, stamp).into_bytes()),
        ] {
            let path = dir.join(name);
            if update { std::fs::create_dir_all(&dir).unwrap(); std::fs::write(&path, &bytes).unwrap(); }
            else if std::fs::read(&path).ok().as_deref() != Some(&bytes[..]) { changed.push(name); }
        }
        assert!(changed.is_empty(), "exports differ from tests/fixtures/golden {changed:?}; if that's intended, run PLANDECK_UPDATE_GOLDEN=1 cargo test and commit them");
    }
}
