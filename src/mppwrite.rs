//! Saving back into a .mpp file.
//!
//! The .mpp format can't be written from scratch here, so saving works by taking the .mpp file
//! the project was opened from and updating, in a copy of it, the values that were changed:
//! task names, durations, dates, % complete and actual dates, constraints, deadlines, priority,
//! task type (fixed units or fixed duration), custom field values and notes; assignment units
//! and work; people's names, initials, groups, rates and availability. Everything else in the
//! file (views, calendars, baselines, settings) stays exactly as it was. Changes that can't be
//! written this way (the plan's structure, links, calendars and a few task settings whose place
//! in newer files isn't known for sure) are reported so the person can save in another format.

use crate::model::*;
use crate::mpp::{epoch, fixed_items, fixed_ranges, i32_at, is_elapsed_unit, min_to_tenths, parse_field_map, parse_props, u32_at, FIELD_MAP_ASSN, FIELD_MAP_RES, FIELD_MAP_TASK};
use chrono::NaiveDateTime;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;

// Task field ids (low 16 bits).
const F_UID: u16 = 86;
const F_CONSTRAINT_TYPE: u16 = 17;
const F_CONSTRAINT_DATE: u16 = 18;
const F_ACTUAL_DURATION: u16 = 28;
const F_DURATION: u16 = 29;
const F_DURATION_UNITS: u16 = 181;
const F_REMAINING_DURATION: u16 = 31;
const F_PERCENT: u16 = 32;
const F_PERCENT_WORK: u16 = 33;
const F_START: u16 = 35;
const F_FINISH: u16 = 36;
const F_EARLY_START: u16 = 37;
const F_EARLY_FINISH: u16 = 38;
/// Where Project 2010 and later keep the start of a manually scheduled task (see mpp.rs).
const F_MANUAL_START: u16 = 387;
const F_ACTUAL_START: u16 = 41;
const F_ACTUAL_FINISH: u16 = 42;
const F_PRIORITY: u16 = 25;
const F_TASK_TYPE: u16 = 128;
const F_DEADLINE: u16 = 437;
const F_NAME: u16 = 14;
const F_NOTES: u16 = 15;
const F_RES_NAME: u16 = 1;
const F_RES_INITIALS: u16 = 2;
const F_RES_GROUP: u16 = 3;
const F_RES_UID: u16 = 27;
const F_RES_MAX_UNITS: u16 = 4;
const F_RES_RATE: u16 = 6;
const F_RES_COST_PER_USE: u16 = 18;
// Assignment field ids.
const F_ASSN_TASK: u16 = 1;
const F_ASSN_RES: u16 = 2;
const F_ASSN_UNITS: u16 = 7;
const F_ASSN_WORK: u16 = 8;
const F_ASSN_ACTUAL_WORK: u16 = 10;
const F_ASSN_REMAINING_WORK: u16 = 12;
const F_ASSN_COST: u16 = 26;

/// What changed between the project as opened and as it is now, in words, for things that
/// can't be written into the .mpp file. Empty when everything can be saved.
pub fn unsupported_changes(base: &Project, cur: &Project) -> Vec<String> {
    let mut out = vec![];
    if base.tasks.len() != cur.tasks.len() || base.tasks.iter().zip(&cur.tasks).any(|(a, b)| a.uid != b.uid) {
        out.push("tasks were added, removed or moved".into());
    } else {
        let mut lv = false;
        let mut ln = false;
        let mut asg = false;
        let mut md = false;
        let mut bl = false;
        let mut settings = false;
        for (a, b) in base.tasks.iter().zip(&cur.tasks) {
            lv |= a.level != b.level;
            let key = |t: &Task| {
                let mut v: Vec<(u32, i64, i64)> = t.preds.iter().map(|l| (l.pred, l.kind.to_ms(), l.lag)).collect();
                v.sort();
                v
            };
            ln |= key(a) != key(b);
            // who is assigned (units and work are written in place)
            let key = |t: &Task| {
                let mut v: Vec<u32> = t.assignments.iter().map(|x| x.res).collect();
                v.sort();
                v
            };
            asg |= key(a) != key(b);
            // a milestone flag that just follows a zero duration is written with the duration
            md |= a.mode != b.mode || (a.milestone != b.milestone && b.milestone != (b.duration == 0));
            bl |= a.baseline != b.baseline;
            // flags kept as meta bits, calendars, and fixed work, whose stored form in newer
            // files isn't known for sure
            settings |= a.effort_driven != b.effort_driven
                || a.ignore_resource_calendar != b.ignore_resource_calendar
                || a.calendar != b.calendar
                || (a.task_type != b.task_type && !b.summary && (b.task_type == TaskType::FixedWork || a.task_type == TaskType::FixedWork));
        }
        if lv {
            out.push("tasks were indented or outdented".into());
        }
        if ln {
            out.push("task links were changed".into());
        }
        if asg {
            out.push("people were assigned to or removed from tasks".into());
        }
        if md {
            out.push("a task was switched between manual and automatic scheduling or made a milestone".into());
        }
        if bl {
            out.push("the baseline was set or cleared".into());
        }
        if settings {
            out.push("a task's calendar, effort driven setting or fixed work type was changed".into());
        }
    }
    if base.resources.len() != cur.resources.len() || base.resources.iter().zip(&cur.resources).any(|(a, b)| a.uid != b.uid) {
        out.push("people were added or removed".into());
    } else if base.resources.iter().zip(&cur.resources).any(|(a, b)| a.kind != b.kind || a.calendar != b.calendar) {
        out.push("a resource's type or calendar was changed".into());
    }
    if base.calendars != cur.calendars
        || base.calendar_uid != cur.calendar_uid
        || base.minutes_per_day != cur.minutes_per_day
        || base.minutes_per_week != cur.minutes_per_week
        || base.days_per_month != cur.days_per_month
    {
        out.push("working time or calendars were changed".into());
    }
    if base.custom_fields != cur.custom_fields {
        out.push("custom columns were changed".into());
    } else if base.tasks.len() == cur.tasks.len() {
        // flags are bits beside a task's record rather than values; they're written when the
        // file is rebuilt
        let flag = |t: &Task, k: usize| t.custom.get(k).is_some_and(|v| flag_is_set(v));
        let flags: Vec<usize> = cur.custom_fields.iter().enumerate().filter(|(_, c)| c.kind() == CustomKind::Flag).map(|(k, _)| k).collect();
        if base.tasks.iter().zip(&cur.tasks).any(|(a, b)| flags.iter().any(|&k| flag(a, k) != flag(b, k))) {
            out.push("custom flags were changed".into());
        }
    }
    // the start (and a cleared name) are written when the file is rebuilt, not in place
    if base.start != cur.start
        || base.manager != cur.manager
        || base.status_date != cur.status_date
        || base.currency != cur.currency
        || (base.name != cur.name && cur.name.trim().is_empty())
    {
        out.push("project information (start, name, manager, status date or currency) was changed".into());
    }
    out
}

/// The dates a .mpp file can hold: days 100 to 65534 after its epoch (1983-12-31); the reader
/// takes anything earlier for "no date".
pub(crate) fn date_range() -> (chrono::NaiveDate, chrono::NaiveDate) {
    let e = epoch().date();
    (e + chrono::Duration::days(100), e + chrono::Duration::days(65534))
}

/// An error naming the first date of the plan a .mpp file can't hold, so the save is refused with
/// a clear reason rather than because the file didn't read back.
pub(crate) fn check_dates(p: &Project) -> Result<(), String> {
    let (lo, hi) = date_range();
    let bad = |d: chrono::NaiveDate| d < lo || d > hi;
    let mut dates: Vec<(String, chrono::NaiveDate)> = vec![("the project start".into(), p.start)];
    dates.extend(p.status_date.map(|d| ("the status date".to_string(), d)));
    for t in &p.tasks {
        let mut add = |what: &str, d: Option<NaiveDateTime>| dates.extend(d.map(|d| (format!("the {what} of \"{}\"", t.name), d.date())));
        add("start", Some(t.start));
        add("finish", Some(t.finish));
        add("constraint date", if t.constraint_type.needs_date() { t.constraint } else { None });
        add("deadline", t.deadline);
        add("actual start", t.actual_start);
        add("actual finish", t.actual_finish);
        add("baseline start", t.baseline.map(|b| b.0));
        add("baseline finish", t.baseline.map(|b| b.1));
    }
    for c in &p.calendars {
        for e in &c.exceptions {
            dates.push((format!("the exception \"{}\" of calendar \"{}\"", e.name, c.name), e.from));
            dates.push((format!("the exception \"{}\" of calendar \"{}\"", e.name, c.name), e.to));
        }
    }
    match dates.into_iter().find(|(_, d)| bad(*d)) {
        Some((what, d)) => Err(format!(
            "A .mpp file can only hold dates from {} to {}, so {what} ({d}) can't be saved in one. Use \"Save as\" and pick PlanDeck or Project XML instead.",
            lo.format("%-d %B %Y"),
            hi.format("%-d %B %Y")
        )),
        None => Ok(()),
    }
}

pub(crate) fn timestamp_bytes(d: Option<NaiveDateTime>) -> [u8; 4] {
    match d {
        None => [0xFF; 4],
        Some(d) => {
            let days = (d.date() - epoch().date()).num_days().clamp(1, 65534) as u16;
            let tenths = (d.time().signed_duration_since(chrono::NaiveTime::MIN).num_seconds() / 6).clamp(0, 14399) as u16;
            let mut b = [0u8; 4];
            b[..2].copy_from_slice(&tenths.to_le_bytes());
            b[2..].copy_from_slice(&days.to_le_bytes());
            b
        }
    }
}

pub(crate) fn utf16_bytes(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    v.extend([0, 0]);
    v
}

/// A small RTF document for a note.
pub fn text_to_rtf(s: &str) -> Vec<u8> {
    let mut body = String::new();
    for ch in s.chars() {
        match ch {
            '\\' => body.push_str("\\\\"),
            '{' => body.push_str("\\{"),
            '}' => body.push_str("\\}"),
            '\n' => body.push_str("\\par\r\n"),
            '\r' => {}
            c if (c as u32) < 128 => body.push(c),
            c => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    body.push_str(&format!("\\u{}?", *u as i16));
                }
            }
        }
    }
    let mut v = format!("{{\\rtf1\\ansi\\ansicpg1252\\deff0{{\\fonttbl{{\\f0\\fnil\\fcharset0 Segoe UI;}}}}\r\n\\viewkind4\\uc1\\pard\\f0\\fs20 {}\\par\r\n}}\r\n", body).into_bytes();
    v.push(0);
    v
}

/// Variable data of one table: entries in VarMeta order, sorted by (uid, field).
struct VarTable {
    header: Vec<u8>,
    entries: Vec<(i32, u32, u32)>, // uid, offset, type (with table prefix in the high word)
    tail: Vec<u8>,
    data: Vec<u8>,
    prefix: u32,
    changed: bool,
}

impl VarTable {
    fn parse(meta: &[u8], data: &[u8], default_prefix: u32) -> Result<VarTable, String> {
        if meta.len() < 24 || u32_at(meta, 0) != Some(0xFADFADBA) {
            return Err("unexpected variable data layout".into());
        }
        let n = u32_at(meta, 8).unwrap_or(0) as usize;
        if meta.len() < 24 + n * 12 {
            return Err("unexpected variable data layout".into());
        }
        let mut entries = Vec::with_capacity(n);
        for k in 0..n {
            let e = 24 + k * 12;
            entries.push((i32_at(meta, e).unwrap(), u32_at(meta, e + 4).unwrap(), u32_at(meta, e + 8).unwrap()));
        }
        let prefix = entries.first().map(|e| e.2 >> 16).filter(|p| *p != 0).unwrap_or(default_prefix);
        Ok(VarTable { header: meta[..24].to_vec(), entries, tail: meta[24 + n * 12..].to_vec(), data: data.to_vec(), prefix, changed: false })
    }

    fn get(&self, uid: i32, field: u16) -> Option<&[u8]> {
        let e = self.entries.iter().find(|e| e.0 == uid && (e.2 & 0xFFFF) as u16 == field)?;
        let off = e.1 as usize;
        let size = i32_at(&self.data, off)?.max(0) as usize;
        self.data.get(off + 4..off + 4 + size)
    }

    /// Set (or with `None` remove) a value. New values are appended to the data.
    fn set(&mut self, uid: i32, field: u16, value: Option<&[u8]>) {
        if self.get(uid, field) == value {
            return;
        }
        let pos = self.entries.iter().position(|e| e.0 == uid && (e.2 & 0xFFFF) as u16 == field);
        match value {
            None => {
                if let Some(p) = pos {
                    self.entries.remove(p);
                    self.changed = true;
                }
            }
            Some(v) => {
                if self.data.len() % 2 == 1 {
                    self.data.push(0);
                }
                let off = self.data.len() as u32;
                self.data.extend((v.len() as i32).to_le_bytes());
                self.data.extend(v);
                match pos {
                    Some(p) => self.entries[p].1 = off,
                    None => {
                        let at = self.entries.iter().position(|e| (e.0, e.2 & 0xFFFF) > (uid, field as u32)).unwrap_or(self.entries.len());
                        self.entries.insert(at, (uid, off, (self.prefix << 16) | field as u32));
                    }
                }
                self.changed = true;
            }
        }
    }

    fn meta_bytes(&self) -> Vec<u8> {
        let mut m = self.header.clone();
        m[8..12].copy_from_slice(&(self.entries.len() as u32).to_le_bytes());
        m[20..24].copy_from_slice(&(self.data.len() as u32).to_le_bytes());
        for (u, o, t) in &self.entries {
            m.extend(u.to_le_bytes());
            m.extend(o.to_le_bytes());
            m.extend(t.to_le_bytes());
        }
        m.extend(&self.tail);
        m
    }
}

fn read_stream<F: std::io::Read + std::io::Seek>(f: &mut cfb::CompoundFile<F>, path: &str) -> Result<Vec<u8>, String> {
    let mut s = f.open_stream(path).map_err(|e| format!("Couldn't read part of the .mpp file ({path}): {e}"))?;
    let mut v = vec![];
    s.read_to_end(&mut v).map_err(|e| e.to_string())?;
    Ok(v)
}

fn write_stream<F: std::io::Read + std::io::Write + std::io::Seek>(f: &mut cfb::CompoundFile<F>, path: &str, data: &[u8]) -> Result<(), String> {
    let mut s = f.create_stream(path).map_err(|e| format!("Couldn't write the .mpp file: {e}"))?;
    s.write_all(data).map_err(|e| format!("Couldn't write the .mpp file: {e}"))?;
    Ok(())
}

/// Write `cur` into a copy of the .mpp file `src` (opened as `base`) at `out`.
/// Returns how many tasks and people were updated.
pub fn write_mpp(src: &Path, out: &Path, base: &Project, cur: &Project) -> Result<(usize, usize), String> {
    let original = std::fs::read(src).map_err(|e| format!("Couldn't copy the original .mpp file: {e}"))?;
    let (bytes, t, r) = write_mpp_bytes(original, base, cur)?;
    // Write next to the target, then move it into place.
    let tmp = out.with_extension("mpp.saving");
    std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, out)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Couldn't save: {e}")
    })?;
    Ok((t, r))
}

/// Write `cur` into a copy of the .mpp file held in `src` (opened as `base`), in memory.
/// Whether `bytes` is a .mpp file from Project 2010 or later, the files that can be updated in place.
pub fn is_project_2010_file(bytes: &[u8]) -> bool {
    cfb::CompoundFile::open(std::io::Cursor::new(bytes)).is_ok_and(|f| f.read_root_storage().any(|e| e.is_storage() && e.name().trim() == "114"))
}

/// A custom field value as a .mpp file keeps it (none for an empty value or a flag, which is a
/// bit beside the record), and for a duration the time unit Project shows it in.
pub(crate) fn custom_to_mpp(p: &Project, kind: CustomKind, v: &str) -> Option<(Vec<u8>, Option<u16>)> {
    let v = v.trim();
    if v.is_empty() {
        return None;
    }
    let num = |s: &str| s.parse::<f64>().ok().filter(|n| n.is_finite());
    match kind {
        CustomKind::Text => Some((utf16_bytes(v), None)),
        CustomKind::Number => num(&v.trim_end_matches('%').trim().replace(',', ".")).map(|n| (n.to_le_bytes().to_vec(), None)),
        CustomKind::Cost => {
            let n = num(&v.trim_start_matches(p.currency.as_str()).trim_start_matches('$').trim().replace(',', ""))?;
            Some(((n * 100.0).round().to_le_bytes().to_vec(), None))
        }
        CustomKind::Date => parse_datetime(v).map(|(d, t)| (timestamp_bytes(Some(d.and_time(t.unwrap_or_default()))).to_vec(), None)),
        CustomKind::Duration => {
            let m = p.parse_dur(v)?;
            let tenths = min_to_tenths(m).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            Some((tenths.to_le_bytes().to_vec(), Some(duration_unit(m, p.minutes_per_day))))
        }
        CustomKind::Flag => None,
    }
}

/// Returns the new file and how many tasks and people were updated.
pub fn write_mpp_bytes(src: Vec<u8>, base: &Project, cur: &Project) -> Result<(Vec<u8>, usize, usize), String> {
    let problems = unsupported_changes(base, cur);
    if !problems.is_empty() {
        return Err(format!(
            "These changes can't be written into a .mpp file: {}.\n\nSaving into .mpp keeps the original file and updates task names, durations, dates, progress, constraints, deadlines, custom columns, notes, assignment units and work, and people's names and rates. Use \"Save as\" and pick PlanDeck or Project XML to keep everything (Project XML opens in desktop project apps).",
            problems.join("; ")
        ));
    }
    check_dates(cur)?;
    // values the reader would leave out, refused here with a clear reason
    for (a, b) in base.resources.iter().zip(&cur.resources) {
        if a.name != b.name && b.name.trim().is_empty() {
            return Err("A person without a name can't be saved into a .mpp file. Give them a name, or use \"Save as\" and pick Project XML.".into());
        }
        if a.initials != b.initials && b.initials.chars().count() > 10 {
            return Err(format!("The initials of {} are longer than the 10 characters a .mpp file holds.", b.name));
        }
        if a.group != b.group && b.group.chars().count() > 60 {
            return Err(format!("The group of {} is longer than the 60 characters a .mpp file holds.", b.name));
        }
    }
    (|| -> Result<(Vec<u8>, usize, usize), String> {
        let mut f = crate::mpp::open_for_writing(src).map_err(|e| format!("The original .mpp file can't be updated ({e})."))?;
        let dir = f
            .read_root_storage()
            .find(|e| e.is_storage() && e.name().trim() == "114")
            .map(|e| e.name().to_string())
            .ok_or("Saving back into .mpp works for files from Project 2010 or later. Use \"Save as\" and pick Project XML instead.")?;
        let p = |s: &str| format!("/{}/{}", dir, s);
        let props = parse_props(&read_stream(&mut f, &p("Props"))?);
        let task_fm = FIELD_MAP_TASK.iter().find_map(|k| props.get(k)).map(|b| parse_field_map(b, 0x0B40)).unwrap_or_default();
        let res_fm = FIELD_MAP_RES.iter().find_map(|k| props.get(k)).map(|b| parse_field_map(b, 0x0C40)).unwrap_or_default();
        let assn_fm = FIELD_MAP_ASSN.iter().find_map(|k| props.get(k)).map(|b| parse_field_map(b, 0x0F40)).unwrap_or_default();
        let off = |id: u16| task_fm.fixed.get(&id).and_then(|(blk, o)| if *blk == 0 { Some(*o) } else { None });
        let uid_off = off(F_UID).ok_or("This .mpp file has a layout that can't be updated.")?;

        // ---- tasks: fixed data ----
        let fmeta = read_stream(&mut f, &p("TBkndTask/FixedMeta"))?;
        let mut fdata = read_stream(&mut f, &p("TBkndTask/FixedData"))?;
        // the record the reader takes for each task: the last one with its UID that isn't deleted
        let mut rec_at: HashMap<i32, (usize, usize)> = HashMap::new();
        for (meta, (a, b)) in fixed_items(&fmeta, &fdata) {
            if u32_at(&meta, 0).is_some_and(|m| m & 2 != 0) {
                continue; // deleted
            }
            if b - a >= uid_off + 4 {
                if let Some(u) = i32_at(&fdata, a + uid_off) {
                    rec_at.insert(u, (a, b));
                }
            }
        }
        let mut tvar = VarTable::parse(&read_stream(&mut f, &p("TBkndTask/VarMeta"))?, &read_stream(&mut f, &p("TBkndTask/Var2Data"))?, 0x0B40)?;
        let mut fixed_changed = false;
        let mut tasks_changed = 0;
        let put = |data: &mut Vec<u8>, rec: (usize, usize), field: u16, bytes: &[u8]| -> bool {
            if let Some(o) = off(field) {
                let at = rec.0 + o;
                if at + bytes.len() <= rec.1 && data[at..at + bytes.len()] != *bytes {
                    data[at..at + bytes.len()].copy_from_slice(bytes);
                    return true;
                }
            }
            false
        };
        // a summary that has started carries its tasks' first actual start (no later than its
        // own start, as Project-saved files do) and, once all of them are finished, the last
        // actual finish
        let actuals = |p: &Project, i: usize| -> (Option<NaiveDateTime>, Option<NaiveDateTime>) {
            let t = &p.tasks[i];
            if !t.summary {
                return (t.actual_start, t.actual_finish);
            }
            let leaves: Vec<&Task> = p.tasks[i + 1..].iter().take_while(|c| c.level > t.level).filter(|c| !c.summary).collect();
            let s = leaves.iter().filter_map(|c| c.actual_start).min().map(|a| a.min(t.start));
            let f = if !leaves.is_empty() && leaves.iter().all(|c| c.actual_finish.is_some()) { leaves.iter().filter_map(|c| c.actual_finish).max() } else { None };
            (s, f)
        };
        for (ti, (a, b)) in base.tasks.iter().zip(&cur.tasks).enumerate() {
            let uid = b.uid as i32;
            let mut touched = false;
            let (a_act, b_act) = (actuals(base, ti), actuals(cur, ti));
            if a.name != b.name {
                tvar.set(uid, F_NAME, Some(&utf16_bytes(&b.name)));
                touched = true;
            }
            if a.notes != b.notes {
                let v = if b.notes.trim().is_empty() { None } else { Some(text_to_rtf(&b.notes)) };
                tvar.set(uid, F_NOTES, v.as_deref());
                touched = true;
            }
            for (k, cf) in cur.custom_fields.iter().enumerate() {
                let (va, vb) = (a.custom.get(k).cloned().unwrap_or_default(), b.custom.get(k).cloned().unwrap_or_default());
                if va == vb || cf.field_id >> 16 != 0x0B40 {
                    continue;
                }
                let field = (cf.field_id & 0xFFFF) as u16;
                let value = custom_to_mpp(cur, cf.kind(), &vb);
                tvar.set(uid, field, value.as_ref().map(|(b, _)| b.as_slice()));
                if let Some(units) = duration_units_field(field) {
                    let u = value.as_ref().and_then(|(_, u)| *u).map(|u| u.to_le_bytes());
                    tvar.set(uid, units, u.as_ref().map(|b| b.as_slice()));
                }
                touched = true;
            }
            let dur_ch = a.duration != b.duration;
            let start_ch = a.start != b.start;
            let fin_ch = a.finish != b.finish;
            let pct_ch = a.percent != b.percent;
            let act_ch = a_act != b_act;
            let con_ch = a.constraint_type != b.constraint_type || a.constraint != b.constraint;
            let other_ch = a.deadline != b.deadline || a.priority != b.priority || a.task_type != b.task_type;
            if dur_ch || start_ch || fin_ch || pct_ch || act_ch || con_ch || other_ch {
                if let Some(&rec) = rec_at.get(&uid) {
                    let mut c = false;
                    // write only what changed, so values the file computed itself stay as they were
                    if dur_ch {
                        let dur = min_to_tenths(b.duration).clamp(0, i32::MAX as i64) as i32;
                        c |= put(&mut fdata, rec, F_DURATION, &dur.to_le_bytes());
                        // the duration written is working time: an elapsed unit becomes its plain one
                        if let Some(o) = off(F_DURATION_UNITS) {
                            if let Some(u) = fdata.get(rec.0 + o..rec.0 + o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).filter(|u| is_elapsed_unit(*u)) {
                                c |= put(&mut fdata, rec, F_DURATION_UNITS, &(u - 1).to_le_bytes());
                            }
                        }
                    }
                    if start_ch {
                        c |= put(&mut fdata, rec, F_START, &timestamp_bytes(Some(b.start)));
                        c |= put(&mut fdata, rec, F_EARLY_START, &timestamp_bytes(Some(b.start)));
                        if b.mode == TaskMode::Manual {
                            c |= put(&mut fdata, rec, F_MANUAL_START, &timestamp_bytes(Some(b.start)));
                        }
                    }
                    if fin_ch {
                        c |= put(&mut fdata, rec, F_FINISH, &timestamp_bytes(Some(b.finish)));
                        c |= put(&mut fdata, rec, F_EARLY_FINISH, &timestamp_bytes(Some(b.finish)));
                    }
                    if con_ch {
                        c |= put(&mut fdata, rec, F_CONSTRAINT_TYPE, &(b.constraint_type.to_ms() as u16).to_le_bytes());
                        c |= put(&mut fdata, rec, F_CONSTRAINT_DATE, &timestamp_bytes(if b.constraint_type.needs_date() { b.constraint } else { None }));
                    }
                    if a.deadline != b.deadline {
                        c |= put(&mut fdata, rec, F_DEADLINE, &timestamp_bytes(b.deadline));
                    }
                    if a.priority != b.priority {
                        c |= put(&mut fdata, rec, F_PRIORITY, &(b.priority.min(1000) as u16).to_le_bytes());
                    }
                    if a.task_type != b.task_type && b.task_type != TaskType::FixedWork {
                        c |= put(&mut fdata, rec, F_TASK_TYPE, &(b.task_type.to_ms() as u16).to_le_bytes());
                    }
                    if pct_ch || dur_ch || act_ch {
                        // progress fields follow the (possibly updated) duration stored in the record
                        let pct = b.percent.min(100) as i64;
                        let dur = off(F_DURATION).and_then(|o| i32_at(&fdata, rec.0 + o)).unwrap_or(0).max(0) as i64;
                        let actual = dur * pct / 100;
                        if pct_ch {
                            c |= put(&mut fdata, rec, F_PERCENT, &(pct as u16).to_le_bytes());
                            c |= put(&mut fdata, rec, F_PERCENT_WORK, &(pct as u16).to_le_bytes());
                        }
                        c |= put(&mut fdata, rec, F_ACTUAL_DURATION, &(actual as i32).to_le_bytes());
                        c |= put(&mut fdata, rec, F_REMAINING_DURATION, &((dur - actual) as i32).to_le_bytes());
                        c |= put(&mut fdata, rec, F_ACTUAL_START, &timestamp_bytes(b_act.0));
                        c |= put(&mut fdata, rec, F_ACTUAL_FINISH, &timestamp_bytes(b_act.1));
                    }
                    fixed_changed |= c;
                    touched |= c;
                }
            }
            if touched {
                tasks_changed += 1;
            }
        }
        if base.name != cur.name && !cur.name.trim().is_empty() {
            tvar.set(0, F_NAME, Some(&utf16_bytes(&cur.name)));
        }

        // ---- assignments: units and work ----
        let ameta = read_stream(&mut f, &p("TBkndAssn/FixedMeta"))?;
        let mut adata = read_stream(&mut f, &p("TBkndAssn/FixedData"))?;
        let aoff = |id: u16| assn_fm.fixed.get(&id).and_then(|(blk, o)| if *blk == 0 { Some(*o) } else { None });
        let mut assn_at: HashMap<(i32, i32), (usize, usize)> = HashMap::new();
        if let (Some(ot), Some(or)) = (aoff(F_ASSN_TASK), aoff(F_ASSN_RES)) {
            for (meta, (s0, s1)) in fixed_items(&ameta, &adata) {
                if meta.first().is_some_and(|b| *b != 0) {
                    continue; // deleted
                }
                if let (Some(t), Some(r)) = (i32_at(&adata[s0..s1], ot), i32_at(&adata[s0..s1], or)) {
                    assn_at.entry((t, r)).or_insert((s0, s1));
                }
            }
        }
        let mut assn_changed = false;
        let rates: HashMap<u32, (f64, f64, ResKind)> = cur.resources.iter().map(|r| (r.uid, (r.rate, r.cost_per_use, r.kind))).collect();
        for (a, b) in base.tasks.iter().zip(&cur.tasks) {
            for nb in &b.assignments {
                let old = a.assignments.iter().find(|x| x.res == nb.res);
                if old.is_some_and(|o| o.units == nb.units && o.work == nb.work) && a.percent == b.percent {
                    continue;
                }
                let Some(&rec) = assn_at.get(&(b.uid as i32, nb.res as i32)) else {
                    return Err(format!("The assignment of task {} can't be found in the .mpp file.", b.name));
                };
                let (rate, per_use, kind) = rates.get(&nb.res).copied().unwrap_or((0.0, 0.0, ResKind::Work));
                let work = if kind == ResKind::Work { nb.work as f64 } else { 0.0 };
                let actual = work * b.percent.min(100) as f64 / 100.0;
                let cost = match kind {
                    ResKind::Work => work / 60.0 * rate + per_use,
                    ResKind::Material => nb.units * rate + per_use,
                    ResKind::Cost => per_use,
                };
                for (field, v) in [
                    (F_ASSN_UNITS, nb.units * 10000.0),
                    (F_ASSN_WORK, work * 1000.0),
                    (F_ASSN_ACTUAL_WORK, actual * 1000.0),
                    (F_ASSN_REMAINING_WORK, (work - actual) * 1000.0),
                    (F_ASSN_COST, cost * 100.0),
                ] {
                    if let Some(o) = aoff(field) {
                        let at = rec.0 + o;
                        if at + 8 <= rec.1 && adata[at..at + 8] != v.to_le_bytes() {
                            adata[at..at + 8].copy_from_slice(&v.to_le_bytes());
                            assn_changed = true;
                        }
                    }
                }
            }
        }

        // ---- people: rates and availability ----
        let rmeta = read_stream(&mut f, &p("TBkndRsc/FixedMeta"))?;
        let mut rdata = read_stream(&mut f, &p("TBkndRsc/FixedData"))?;
        let roff = |id: u16| res_fm.fixed.get(&id).and_then(|(blk, o)| if *blk == 0 { Some(*o) } else { None });
        let mut rfixed_changed = false;
        if base.resources.iter().zip(&cur.resources).any(|(a, b)| a.rate != b.rate || a.max_units != b.max_units || a.cost_per_use != b.cost_per_use) {
            let ou = roff(F_RES_UID).ok_or("This .mpp file has a layout where people's rates can't be updated.")?;
            let mut res_at: HashMap<i32, (usize, usize)> = HashMap::new();
            for (s0, s1) in fixed_ranges(&rmeta, &rdata) {
                if let Some(u) = i32_at(&rdata[s0..s1], ou) {
                    res_at.entry(u).or_insert((s0, s1));
                }
            }
            for (a, b) in base.resources.iter().zip(&cur.resources) {
                if a.rate == b.rate && a.max_units == b.max_units && a.cost_per_use == b.cost_per_use {
                    continue;
                }
                let rec = *res_at.get(&(b.uid as i32)).ok_or_else(|| format!("{} can't be found in the .mpp file.", b.name))?;
                for (field, v) in [(F_RES_RATE, b.rate), (F_RES_MAX_UNITS, b.max_units * 10000.0), (F_RES_COST_PER_USE, b.cost_per_use * 100.0)] {
                    if let Some(o) = roff(field) {
                        let at = rec.0 + o;
                        if at + 8 <= rec.1 && rdata[at..at + 8] != v.to_le_bytes() {
                            rdata[at..at + 8].copy_from_slice(&v.to_le_bytes());
                            rfixed_changed = true;
                        }
                    }
                }
            }
        }

        // ---- people ----
        let mut rvar = VarTable::parse(&read_stream(&mut f, &p("TBkndRsc/VarMeta"))?, &read_stream(&mut f, &p("TBkndRsc/Var2Data"))?, 0x0C40)?;
        let mut res_changed = 0;
        for (a, b) in base.resources.iter().zip(&cur.resources) {
            let uid = b.uid as i32;
            let mut touched = false;
            for (field, va, vb) in [(F_RES_NAME, &a.name, &b.name), (F_RES_INITIALS, &a.initials, &b.initials), (F_RES_GROUP, &a.group, &b.group)] {
                if va != vb {
                    let v = if vb.is_empty() { None } else { Some(utf16_bytes(vb)) };
                    rvar.set(uid, field, v.as_deref());
                    touched = true;
                }
            }
            if touched || a.rate != b.rate || a.max_units != b.max_units || a.cost_per_use != b.cost_per_use {
                res_changed += 1;
            }
        }

        if fixed_changed {
            write_stream(&mut f, &p("TBkndTask/FixedData"), &fdata)?;
        }
        if assn_changed {
            write_stream(&mut f, &p("TBkndAssn/FixedData"), &adata)?;
        }
        if rfixed_changed {
            write_stream(&mut f, &p("TBkndRsc/FixedData"), &rdata)?;
        }
        if tvar.changed {
            write_stream(&mut f, &p("TBkndTask/Var2Data"), &tvar.data)?;
            write_stream(&mut f, &p("TBkndTask/VarMeta"), &tvar.meta_bytes())?;
        }
        if rvar.changed {
            write_stream(&mut f, &p("TBkndRsc/Var2Data"), &rvar.data)?;
            write_stream(&mut f, &p("TBkndRsc/VarMeta"), &rvar.meta_bytes())?;
        }
        f.flush().map_err(|e| format!("Couldn't write the .mpp file: {e}"))?;
        let written = f.into_inner().into_inner();

        // ---- read it back to make sure the file is sound ----
        let back = crate::mpp::read_mpp_bytes(written.clone(), "check").map_err(|e| format!("The updated file didn't read back correctly, so nothing was saved ({e})."))?;
        let mut diff: Vec<String> = vec![];
        if back.tasks.len() != cur.tasks.len() {
            diff.push(format!("{} tasks instead of {}", back.tasks.len(), cur.tasks.len()));
        }
        for (x, y) in back.tasks.iter().zip(&cur.tasks) {
            let cv = |p: &Project, t: &Task, f: &CustomField| {
                p.custom_fields.iter().position(|g| g.field_id == f.field_id).and_then(|k| t.custom.get(k)).map(|s| s.trim().to_string()).unwrap_or_default()
            };
            let asg = |t: &Task| {
                let mut v: Vec<(u32, i64, i64)> = t.assignments.iter().map(|a| (a.res, (a.units * 1000.0).round() as i64, a.work)).collect();
                v.sort();
                v
            };
            let checks = [
                ("id", x.uid != y.uid),
                ("name", x.name != y.name),
                ("% complete", x.percent != y.percent),
                ("duration", x.duration != y.duration),
                ("constraint", x.constraint_type != y.constraint_type || x.constraint != y.constraint),
                ("deadline", x.deadline != y.deadline),
                ("priority", x.priority != y.priority),
                // a summary's actual dates follow its tasks
                ("actual start", !y.summary && x.actual_start != y.actual_start),
                ("actual finish", !y.summary && x.actual_finish != y.actual_finish),
                ("assignments", asg(x) != asg(y)),
                ("notes", x.notes.trim() != y.notes.trim()),
                ("custom fields", cur.custom_fields.iter().any(|f| cv(&back, x, f) != cv(cur, y, f))),
            ];
            for (what, bad) in checks {
                if bad && diff.len() < 3 {
                    diff.push(format!("{what} of \"{}\"", y.name));
                }
            }
        }
        if back.resources.len() != cur.resources.len() {
            diff.push(format!("{} people instead of {}", back.resources.len(), cur.resources.len()));
        }
        for (x, y) in back.resources.iter().zip(&cur.resources) {
            // (a person without initials reads back with ones made from the name)
            let initials = !y.initials.is_empty() && x.initials != y.initials;
            if (x.uid != y.uid || x.name != y.name || initials || x.group != y.group || x.rate != y.rate || (x.max_units - y.max_units).abs() > 1e-9 || x.cost_per_use != y.cost_per_use)
                && diff.len() < 3
            {
                diff.push(format!("details of {}", y.name));
            }
        }
        if !diff.is_empty() {
            return Err(format!("The updated file didn't read back the same as the plan ({}), so nothing was saved. Use \"Save as\" and pick Project XML instead.", diff.join("; ")));
        }
        Ok((written, tasks_changed, res_changed))
    })()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpp::{read_mpp, read_mpp_bytes};
    use crate::mppbuild::{build_mpp, Template};
    use crate::xmlio::tests::{full_project, not_plan_data};
    use serde_json::Value;

    /// Custom values are a list by column; trailing empty values don't matter.
    fn trim(v: &Value) -> Value {
        match v.as_array() {
            Some(l) if !l.is_empty() && l.iter().all(|x| x.is_string()) => Value::from(l[..l.iter().rposition(|s| s != "").map_or(0, |i| i + 1)].to_vec()),
            _ => v.clone(),
        }
    }

    /// Saving into a .mpp file never drops a change without saying so: each saved field, changed on
    /// its own, is either written into the file or reported (by `unsupported_changes`, or by
    /// `write_mpp` refusing to save).
    #[test]
    fn every_saved_field_is_written_to_mpp_or_reported() {
        // the plan has the custom column the fixture has, with a value elsewhere so the column is kept
        let mut plan = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        plan.custom_fields = full_project().custom_fields;
        plan.set_custom_value(plan.tasks.len() - 1, 0, "Site".into());
        let built = build_mpp(Template::Seed, &plan).unwrap();
        let dir = std::env::temp_dir().join(format!("plandeck-mppwrite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("base.mpp");
        std::fs::write(&src, &built).unwrap();
        let base = read_mpp_bytes(built, "base").unwrap();
        let (b, donor) = (serde_json::to_value(&base).unwrap(), serde_json::to_value(full_project()).unwrap());

        // (field, where it is in the saved form, a different value for it)
        let mut changes: Vec<(String, String, Value)> = vec![];
        let leaf = base.tasks.iter().position(|t| !t.summary).unwrap();
        for (list, ty, i) in [("tasks", "Task", leaf), ("resources", "Resource", 0)] {
            for (k, v) in b[list][i].as_object().unwrap().iter().filter(|(k, _)| !not_plan_data(ty, k)) {
                if let Some(new) = donor[list].as_array().unwrap().iter().map(|x| &x[k]).find(|x| trim(x) != trim(v)) {
                    changes.push((format!("{ty}.{k}"), format!("/{list}/{i}/{k}"), new.clone()));
                }
            }
        }
        for (k, v) in b.as_object().unwrap().iter().filter(|(k, _)| !not_plan_data("Project", k) && *k != "tasks" && *k != "resources") {
            if trim(&donor[k]) != trim(v) {
                changes.push((format!("Project.{k}"), format!("/{k}"), donor[k].clone()));
            }
        }

        let mut silent = vec![];
        for (name, at, new) in changes {
            let mut j = b.clone();
            *j.pointer_mut(&at).unwrap() = new;
            let Ok(mut cur) = serde_json::from_value::<Project>(j) else { continue };
            cur.schedule();
            if !unsupported_changes(&base, &cur).is_empty() {
                continue;
            }
            let out = dir.join("out.mpp");
            // write_mpp also refuses when the file doesn't read back as the plan; that only counts
            // when the reason names this field, not when the change happened to move some date
            if let Err(e) = write_mpp(&src, &out, &base, &cur) {
                let field = name.rsplit('.').next().unwrap().replace('_', " ");
                if !e.to_lowercase().contains(&field) {
                    silent.push(format!("{name}: refused for another reason ({e})"));
                }
                continue;
            }
            let back = serde_json::to_value(read_mpp(&out).unwrap()).unwrap();
            let want = serde_json::to_value(&cur).unwrap();
            let (w, g) = (trim(want.pointer(&at).unwrap()), back.pointer(&at).map(trim).unwrap_or(Value::Null));
            // values that aren't used: the manual start of an automatically scheduled task (here and in
            // Microsoft Project)
            let unused = name == "Task.manual_start" && cur.tasks[leaf].mode == TaskMode::Auto;
            if w != g && !unused {
                silent.push(format!("{name}: saved {w}, read back {g}"));
            }
        }
        assert!(silent.is_empty(), "a .mpp save drops these changes without reporting them:\n{}", silent.join("\n"));
    }

    /// A stream of the project storage of `bytes`, changed by `f`.
    fn patch(bytes: Vec<u8>, stream: &str, f: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut cf = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
        let path = format!("/   114/{stream}");
        let v = {
            let mut v = vec![];
            cf.open_stream(&path).unwrap().read_to_end(&mut v).unwrap();
            f(&mut v);
            v
        };
        write_stream(&mut cf, &path, &v).unwrap();
        cf.flush().unwrap();
        cf.into_inner().into_inner()
    }

    /// When a task's record is there twice, once marked deleted, the live one (which is what the
    /// file reads as) is the one updated.
    #[test]
    fn deleted_task_records_are_not_written_to() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        let built = build_mpp(Template::Seed, &p).unwrap();
        let leaf = p.tasks.iter().position(|t| !t.summary).unwrap();
        let uid = p.tasks[leaf].uid as i32;
        let (meta, data) = {
            let mut cf = cfb::CompoundFile::open(std::io::Cursor::new(built.clone())).unwrap();
            (read_stream(&mut cf, "/   114/TBkndTask/FixedMeta").unwrap(), read_stream(&mut cf, "/   114/TBkndTask/FixedData").unwrap())
        };
        let (isz, offs) = crate::mpp::fixed_layout(&meta, &data).unwrap();
        let k = offs.iter().position(|&o| i32_at(&data, o) == Some(uid)).unwrap();
        let (a, b) = fixed_ranges(&meta, &data)[k];
        let rec = data[a..b].to_vec();
        let at = data.len() as u32;
        // the record again at the end, and the first one marked deleted
        let file = patch(built, "TBkndTask/FixedData", |d| d.extend(&rec));
        let file = patch(file, "TBkndTask/FixedMeta", |m| {
            let mut item = m[16 + k * isz..16 + (k + 1) * isz].to_vec();
            item[4..8].copy_from_slice(&at.to_le_bytes());
            m[16 + k * isz] |= 2;
            m.extend(item);
            let n = u32_at(m, 8).unwrap() + 1;
            m[8..12].copy_from_slice(&n.to_le_bytes());
            m[12..16].copy_from_slice(&(at + rec.len() as u32).to_le_bytes());
        });
        let file = patch(file, "TBkndTask/Fixed2Meta", |m| {
            let isz2 = (m.len() - 16) / offs.len();
            let item = m[16 + k * isz2..16 + (k + 1) * isz2].to_vec();
            m.extend(item);
            let n = u32_at(m, 8).unwrap() + 1;
            m[8..12].copy_from_slice(&n.to_le_bytes());
        });
        let base = read_mpp_bytes(file.clone(), "x").unwrap();
        let mut cur = base.clone();
        cur.tasks[leaf].duration += cur.minutes_per_day;
        cur.schedule();
        let (saved, _, _) = write_mpp_bytes(file, &base, &cur).unwrap();
        assert_eq!(read_mpp_bytes(saved, "y").unwrap().tasks[leaf].duration, cur.tasks[leaf].duration);
    }

    /// Initials, groups and names that a .mpp file can't hold are refused rather than lost, and
    /// those it can hold are written.
    #[test]
    fn people_details_the_file_cant_hold_are_refused() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        let built = build_mpp(Template::Seed, &p).unwrap();
        let base = read_mpp_bytes(built.clone(), "x").unwrap();
        let try_save = |f: &dyn Fn(&mut Resource)| {
            let mut cur = base.clone();
            f(&mut cur.resources[0]);
            write_mpp_bytes(built.clone(), &base, &cur).map(|(b, _, _)| read_mpp_bytes(b, "y").unwrap().resources[0].clone())
        };
        assert!(try_save(&|r| r.initials = "ABCDEFGHIJK".into()).unwrap_err().contains("initials"));
        assert!(try_save(&|r| r.group = "G".repeat(61)).unwrap_err().contains("group"));
        assert!(try_save(&|r| r.name = "  ".into()).unwrap_err().contains("name"));
        let r = try_save(&|r| {
            r.initials = "XY".into();
            r.group = "Crew".into();
            r.name = " Spaced ".into();
        })
        .unwrap();
        assert_eq!((r.initials.as_str(), r.group.as_str(), r.name.as_str()), ("XY", "Crew", " Spaced "));
    }

    /// A damaged .mpp file (found by fuzz.rs) whose MiniFAT runs past the end of its mini stream:
    /// it opens, but saving into it, either way, crashed inside the cfb crate. Now the container
    /// is copied into a sound one first, and the save gives a readable file.
    #[test]
    fn saving_into_a_damaged_container_doesnt_crash() {
        let packed = include_bytes!("../tests/fixtures/damaged/minifat-past-mini-stream.mpp.zlib");
        let bytes = miniz_oxide::inflate::decompress_to_vec_zlib(packed).unwrap();
        assert!(cfb::CompoundFile::open_strict(std::io::Cursor::new(&bytes[..])).is_err());
        let base = read_mpp_bytes(bytes.clone(), "damaged").unwrap();
        let mut cur = base.clone();
        let i = cur.tasks.iter().position(|t| !t.summary).unwrap();
        cur.tasks[i].name = "Renamed".into();
        cur.schedule();
        // rebuilt from the original, or refused as a template (the app then writes a new file)
        let rebuilt = build_mpp(Template::Original(&bytes, &base), &cur);
        assert!(matches!(rebuilt, Ok(_) | Err(crate::mppbuild::BuildError::Template(_))), "{:?}", rebuilt.err().map(String::from));
        if unsupported_changes(&base, &cur).is_empty() {
            let _ = write_mpp_bytes(bytes.clone(), &base, &cur);
        }
        // saving it as the app does gives a file with the change, or says why it can't
        let dir = std::env::temp_dir().join(format!("plandeck-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, out) = (dir.join("damaged.mpp"), dir.join("saved.mpp"));
        std::fs::write(&src, &bytes).unwrap();
        let saved = crate::files::save_mpp(&cur, &out, Some((&src, &base, None)));
        let back = saved.clone().map(|_| read_mpp(&out));
        let _ = std::fs::remove_dir_all(&dir);
        match back {
            Ok(back) => assert_eq!(back.unwrap().tasks[i].name, "Renamed"),
            Err(e) => assert!(e.contains("can't be updated"), "{e}"),
        }
    }
}
