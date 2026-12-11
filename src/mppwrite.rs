//! In-place updater for Microsoft Project 2010+ .mpp files.

use crate::model::*;
use crate::mpp::{
    epoch, fid::*, fixed_items, fixed_ranges, i32_at, is_elapsed_unit, min_to_tenths, parse_props, summary_actuals,
    u32_at, FieldMap, MppFile, FIELD_MAP_ASSN, FIELD_MAP_RES, FIELD_MAP_TASK,
};
use chrono::NaiveDateTime;
use std::collections::HashMap;
use std::path::Path;

pub fn unsupported_changes(base: &Project, cur: &Project) -> Vec<String> {
    let mut out = vec![];
    if base.tasks.len() != cur.tasks.len() || base.tasks.iter().zip(&cur.tasks).any(|(a, b)| a.uid != b.uid) {
        out.push("tasks were added, removed or moved".into());
    } else {
        let mut flags = [false; 6];
        for (a, b) in base.tasks.iter().zip(&cur.tasks) {
            let mut la: Vec<_> = a.preds.iter().map(|l| (l.pred, l.kind.to_ms(), l.lag)).collect();
            let mut lb: Vec<_> = b.preds.iter().map(|l| (l.pred, l.kind.to_ms(), l.lag)).collect();
            la.sort(); lb.sort();
            let mut aa: Vec<u32> = a.assignments.iter().map(|x| x.res).collect();
            let mut ab: Vec<u32> = b.assignments.iter().map(|x| x.res).collect();
            aa.sort(); ab.sort();
            flags[0] |= a.level != b.level;
            flags[1] |= la != lb;
            flags[2] |= aa != ab;
            flags[3] |= a.mode != b.mode || (a.milestone != b.milestone && b.milestone != (b.duration == 0));
            flags[4] |= a.baseline != b.baseline;
            flags[5] |= a.effort_driven != b.effort_driven || a.ignore_resource_calendar != b.ignore_resource_calendar
                || a.calendar != b.calendar
                || (a.task_type != b.task_type && !b.summary && (b.task_type == TaskType::FixedWork || a.task_type == TaskType::FixedWork));
        }
        const MSGS: [&str; 6] = [
            "tasks were indented or outdented",
            "task links were changed",
            "people were assigned to or removed from tasks",
            "a task was switched between manual and automatic scheduling or made a milestone",
            "the baseline was set or cleared",
            "a task's calendar, effort driven setting or fixed work type was changed",
        ];
        for (on, msg) in flags.into_iter().zip(MSGS) { if on { out.push(msg.into()); } }
    }
    if base.resources.len() != cur.resources.len() || base.resources.iter().zip(&cur.resources).any(|(a, b)| a.uid != b.uid) {
        out.push("people were added or removed".into());
    } else if base.resources.iter().zip(&cur.resources).any(|(a, b)| a.kind != b.kind || a.calendar != b.calendar) {
        out.push("a resource's type or calendar was changed".into());
    }
    if (base.calendars != cur.calendars) || base.calendar_uid != cur.calendar_uid
        || (base.minutes_per_day, base.minutes_per_week, base.days_per_month) != (cur.minutes_per_day, cur.minutes_per_week, cur.days_per_month)
    {
        out.push("working time or calendars were changed".into());
    }
    if base.custom_fields != cur.custom_fields {
        out.push("custom columns were changed".into());
    } else if base.tasks.len() == cur.tasks.len() {
        let fcols: Vec<usize> = cur.custom_fields.iter().enumerate().filter(|(_, c)| c.kind() == CustomKind::Flag).map(|(k, _)| k).collect();
        let is_set = |t: &Task, k: usize| t.custom.get(k).is_some_and(|v| flag_is_set(v));
        if base.tasks.iter().zip(&cur.tasks).any(|(a, b)| fcols.iter().any(|&k| is_set(a, k) != is_set(b, k))) {
            out.push("custom flags were changed".into());
        }
    }
    if base.start != cur.start || base.manager != cur.manager || base.status_date != cur.status_date
        || base.currency != cur.currency || (base.name != cur.name && cur.name.trim().is_empty())
    {
        out.push("project information (start, name, manager, status date or currency) was changed".into());
    }
    out
}

pub(crate) fn check_dates(p: &Project) -> Result<(), String> {
    let e = epoch().date();
    let (lo, hi) = (e + chrono::Duration::days(100), e + chrono::Duration::days(65534));
    let mut dates = vec![("the project start".to_string(), p.start)];
    dates.extend(p.status_date.map(|d| ("the status date".into(), d)));
    for t in &p.tasks {
        for (what, d) in [
            ("start", Some(t.start)), ("finish", Some(t.finish)),
            ("constraint date", t.constraint_type.needs_date().then_some(t.constraint).flatten()),
            ("deadline", t.deadline), ("actual start", t.actual_start), ("actual finish", t.actual_finish),
            ("baseline start", t.baseline.map(|b| b.0)), ("baseline finish", t.baseline.map(|b| b.1)),
        ] {
            if let Some(d) = d { dates.push((format!("the {what} of \"{}\"", t.name), d.date())); }
        }
    }
    for c in &p.calendars {
        for ex in &c.exceptions {
            let label = format!("the exception \"{}\" of calendar \"{}\"", ex.name, c.name);
            dates.push((label.clone(), ex.from));
            dates.push((label, ex.to));
        }
    }
    match dates.into_iter().find(|(_, d)| *d < lo || *d > hi) {
        Some((what, d)) => Err(format!(
            "A .mpp file can only hold dates from {} to {}, so {what} ({d}) can't be saved in one. Use \"Save as\" and pick PlanDeck or Project XML instead.",
            lo.format("%-d %B %Y"), hi.format("%-d %B %Y")
        )),
        None => Ok(()),
    }
}

pub(crate) fn timestamp_bytes(d: Option<NaiveDateTime>) -> [u8; 4] {
    let Some(d) = d else { return [0xFF; 4] };
    let days = (d.date() - epoch().date()).num_days().clamp(1, 65534) as u16;
    let tenths = (d.time().signed_duration_since(chrono::NaiveTime::MIN).num_seconds() / 6).clamp(0, 14399) as u16;
    let mut b = [0u8; 4];
    b[..2].copy_from_slice(&tenths.to_le_bytes());
    b[2..].copy_from_slice(&days.to_le_bytes());
    b
}

pub(crate) fn utf16_bytes(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
    v.extend([0, 0]);
    v
}

pub fn text_to_rtf(s: &str) -> Vec<u8> {
    let mut body = String::new();
    for ch in s.chars() {
        match ch {
            '\\' => body.push_str("\\\\"), '{' => body.push_str("\\{"), '}' => body.push_str("\\}"),
            '\n' => body.push_str("\\par\r\n"), '\r' => {}
            c if (c as u32) < 128 => body.push(c),
            c => { let mut buf = [0u16; 2]; for u in c.encode_utf16(&mut buf) { body.push_str(&format!("\\u{}?", *u as i16)); } }
        }
    }
    let mut v = format!("{{\\rtf1\\ansi\\ansicpg1252\\deff0{{\\fonttbl{{\\f0\\fnil\\fcharset0 Segoe UI;}}}}\r\n\\viewkind4\\uc1\\pard\\f0\\fs20 {body}\\par\r\n}}\r\n").into_bytes();
    v.push(0);
    v
}

struct VarTable {
    header: Vec<u8>,
    entries: Vec<(i32, u32, u32)>,
    tail: Vec<u8>,
    data: Vec<u8>,
    prefix: u32,
    changed: bool,
}

impl VarTable {
    fn parse(meta: &[u8], data: &[u8], default_prefix: u32) -> Result<Self, String> {
        let n = u32_at(meta, 8).unwrap_or(0) as usize;
        if meta.len() < 24 || u32_at(meta, 0) != Some(0xFADFADBA) || meta.len() < 24 + n * 12 {
            return Err("unexpected variable data layout".into());
        }
        let entries: Vec<_> = (0..n).map(|k| {
            let e = 24 + k * 12;
            (i32_at(meta, e).unwrap(), u32_at(meta, e + 4).unwrap(), u32_at(meta, e + 8).unwrap())
        }).collect();
        let prefix = entries.first().map(|e| e.2 >> 16).filter(|p| *p != 0).unwrap_or(default_prefix);
        Ok(Self { header: meta[..24].to_vec(), entries, tail: meta[24 + n * 12..].to_vec(), data: data.to_vec(), prefix, changed: false })
    }

    fn get(&self, uid: i32, field: u16) -> Option<&[u8]> {
        let off = self.entries.iter().find(|e| e.0 == uid && (e.2 & 0xFFFF) as u16 == field)?.1 as usize;
        let size = i32_at(&self.data, off)?.max(0) as usize;
        self.data.get(off + 4..off + 4 + size)
    }

    fn set(&mut self, uid: i32, field: u16, value: Option<&[u8]>) {
        if self.get(uid, field) == value { return; }
        let pos = self.entries.iter().position(|e| e.0 == uid && (e.2 & 0xFFFF) as u16 == field);
        match value {
            None => if let Some(p) = pos { self.entries.remove(p); self.changed = true; },
            Some(v) => {
                if self.data.len() % 2 == 1 { self.data.push(0); }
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
        for &(u, o, t) in &self.entries { m.extend(u.to_le_bytes()); m.extend(o.to_le_bytes()); m.extend(t.to_le_bytes()); }
        m.extend(&self.tail);
        m
    }
}

pub fn write_mpp(src: &Path, out: &Path, base: &Project, cur: &Project) -> Result<(usize, usize), String> {
    let original = std::fs::read(src).map_err(|e| format!("Couldn't copy the original .mpp file: {e}"))?;
    let (bytes, t, r) = write_mpp_bytes(original, base, cur)?;
    crate::storage::write_replacing(out, &bytes).map_err(|e| format!("Couldn't save: {e}"))?;
    Ok((t, r))
}

pub fn is_project_2010_file(bytes: &[u8]) -> bool {
    cfb::CompoundFile::open(std::io::Cursor::new(bytes)).is_ok_and(|f| f.read_root_storage().any(|e| e.is_storage() && e.name().trim() == "114"))
}

pub(crate) fn custom_to_mpp(p: &Project, kind: CustomKind, v: &str) -> Option<(Vec<u8>, Option<u16>)> {
    let v = v.trim();
    if v.is_empty() { return None; }
    let num = |s: &str| s.parse::<f64>().ok().filter(|n| n.is_finite());
    match kind {
        CustomKind::Text => Some((utf16_bytes(v), None)),
        CustomKind::Number => num(&v.trim_end_matches('%').trim().replace(',', ".")).map(|n| (n.to_le_bytes().to_vec(), None)),
        CustomKind::Cost => num(&v.trim_start_matches(p.currency.as_str()).trim_start_matches('$').trim().replace(',', "")).map(|n| ((n * 100.0).round().to_le_bytes().to_vec(), None)),
        CustomKind::Date => parse_datetime(v).map(|(d, t)| (timestamp_bytes(Some(d.and_time(t.unwrap_or_default()))).to_vec(), None)),
        CustomKind::Duration => {
            let m = p.parse_dur(v)?;
            Some(((min_to_tenths(m).clamp(i32::MIN as i64, i32::MAX as i64) as i32).to_le_bytes().to_vec(), Some(duration_unit(m, p.minutes_per_day))))
        }
        CustomKind::Flag => None,
    }
}

fn patch_field(fm: &FieldMap, data: &mut [u8], rec: (usize, usize), field: u16, bytes: &[u8]) -> bool {
    let Some(o) = fm.off0(field) else { return false };
    let at = rec.0 + o;
    if at + bytes.len() <= rec.1 && data[at..at + bytes.len()] != *bytes {
        data[at..at + bytes.len()].copy_from_slice(bytes);
        return true;
    }
    false
}

pub fn write_mpp_bytes(src: Vec<u8>, base: &Project, cur: &Project) -> Result<(Vec<u8>, usize, usize), String> {
    let problems = unsupported_changes(base, cur);
    if !problems.is_empty() {
        return Err(format!(
            "These changes can't be written into a .mpp file: {}.\n\nSaving into .mpp keeps the original file and updates task names, durations, dates, progress, constraints, deadlines, custom columns, notes, assignment units and work, and people's names and rates. Use \"Save as\" and pick PlanDeck or Project XML to keep everything (Project XML opens in desktop project apps).",
            problems.join("; ")
        ));
    }
    check_dates(cur)?;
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
    let mut f = MppFile::open_114(src, "Saving back into .mpp works for files from Project 2010 or later. Use \"Save as\" and pick Project XML instead.")
        .map_err(|e| if e.starts_with("The template") { format!("The original .mpp file can't be updated ({e}).") } else { e })?;
    let props = parse_props(&f.read_req("Props")?);
    let task_fm = FIELD_MAP_TASK.iter().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, 0x0B40)).unwrap_or_default();
    let res_fm = FIELD_MAP_RES.iter().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, 0x0C40)).unwrap_or_default();
    let assn_fm = FIELD_MAP_ASSN.iter().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, 0x0F40)).unwrap_or_default();
    let uid_off = task_fm.off0(T_UID).ok_or("This .mpp file has a layout that can't be updated.")?;

    // Tasks
    let (fmeta, mut fdata) = (f.read_req("TBkndTask/FixedMeta")?, f.read_req("TBkndTask/FixedData")?);
    let mut rec_at = HashMap::new();
    for (meta, (a, b)) in fixed_items(&fmeta, &fdata) {
        if u32_at(&meta, 0).is_some_and(|m| m & 2 != 0) || b - a < uid_off + 4 { continue; }
        if let Some(u) = i32_at(&fdata, a + uid_off) { rec_at.insert(u, (a, b)); }
    }
    let mut tvar = VarTable::parse(&f.read_req("TBkndTask/VarMeta")?, &f.read_req("TBkndTask/Var2Data")?, 0x0B40)?;
    let (mut fixed_changed, mut tasks_changed) = (false, 0);
    let (base_act, cur_act) = (summary_actuals(base), summary_actuals(cur));
    for (ti, (a, b)) in base.tasks.iter().zip(&cur.tasks).enumerate() {
        let (uid, mut touched) = (b.uid as i32, false);
        if a.name != b.name { tvar.set(uid, T_NAME, Some(&utf16_bytes(&b.name))); touched = true; }
        if a.notes != b.notes {
            let v = (!b.notes.trim().is_empty()).then(|| text_to_rtf(&b.notes));
            tvar.set(uid, T_NOTES, v.as_deref());
            touched = true;
        }
        for (k, cf) in cur.custom_fields.iter().enumerate() {
            let (va, vb) = (a.custom.get(k).map(String::as_str).unwrap_or(""), b.custom.get(k).map(String::as_str).unwrap_or(""));
            if va == vb || cf.field_id >> 16 != 0x0B40 { continue; }
            let field = (cf.field_id & 0xFFFF) as u16;
            let value = custom_to_mpp(cur, cf.kind(), vb);
            tvar.set(uid, field, value.as_ref().map(|(b, _)| b.as_slice()));
            if let Some(units) = duration_units_field(field) {
                let u = value.as_ref().and_then(|(_, u)| *u).map(u16::to_le_bytes);
                tvar.set(uid, units, u.as_ref().map(|b| b.as_slice()));
            }
            touched = true;
        }
        let (dur_ch, start_ch, fin_ch, pct_ch, act_ch) = (a.duration != b.duration, a.start != b.start, a.finish != b.finish, a.percent != b.percent, base_act[ti] != cur_act[ti]);
        let con_ch = a.constraint_type != b.constraint_type || a.constraint != b.constraint;
        if dur_ch || start_ch || fin_ch || pct_ch || act_ch || con_ch || a.deadline != b.deadline || a.priority != b.priority || a.task_type != b.task_type {
          if let Some(&rec) = rec_at.get(&uid) {
            let mut c = false;
            if dur_ch {
                let dur = min_to_tenths(b.duration).clamp(0, i32::MAX as i64) as i32;
                c |= patch_field(&task_fm, &mut fdata, rec, T_DURATION, &dur.to_le_bytes());
                if let Some(u) = task_fm.off0(T_DURATION_UNITS).and_then(|o| fdata.get(rec.0 + o..rec.0 + o + 2)).map(|s| u16::from_le_bytes([s[0], s[1]])).filter(|u| is_elapsed_unit(*u)) {
                    c |= patch_field(&task_fm, &mut fdata, rec, T_DURATION_UNITS, &(u - 1).to_le_bytes());
                }
            }
            if start_ch {
                let sb = timestamp_bytes(Some(b.start));
                c |= patch_field(&task_fm, &mut fdata, rec, T_START, &sb);
                c |= patch_field(&task_fm, &mut fdata, rec, T_EARLY_START, &sb);
                if b.mode == TaskMode::Manual { c |= patch_field(&task_fm, &mut fdata, rec, T_MANUAL_START, &sb); }
            }
            if fin_ch {
                let fb = timestamp_bytes(Some(b.finish));
                c |= patch_field(&task_fm, &mut fdata, rec, T_FINISH, &fb);
                c |= patch_field(&task_fm, &mut fdata, rec, T_EARLY_FINISH, &fb);
            }
            if con_ch {
                c |= patch_field(&task_fm, &mut fdata, rec, T_CONSTRAINT_TYPE, &(b.constraint_type.to_ms() as u16).to_le_bytes());
                c |= patch_field(&task_fm, &mut fdata, rec, T_CONSTRAINT_DATE, &timestamp_bytes(b.constraint_type.needs_date().then_some(b.constraint).flatten()));
            }
            if a.deadline != b.deadline { c |= patch_field(&task_fm, &mut fdata, rec, T_DEADLINE, &timestamp_bytes(b.deadline)); }
            if a.priority != b.priority { c |= patch_field(&task_fm, &mut fdata, rec, T_PRIORITY, &(b.priority.min(1000) as u16).to_le_bytes()); }
            if a.task_type != b.task_type && b.task_type != TaskType::FixedWork {
                c |= patch_field(&task_fm, &mut fdata, rec, T_TYPE, &(b.task_type.to_ms() as u16).to_le_bytes());
            }
            if pct_ch || dur_ch || act_ch {
                let pct = b.percent.min(100) as i64;
                let dur = task_fm.off0(T_DURATION).and_then(|o| i32_at(&fdata, rec.0 + o)).unwrap_or(0).max(0) as i64;
                let actual = dur * pct / 100;
                if pct_ch {
                    c |= patch_field(&task_fm, &mut fdata, rec, T_PERCENT, &(pct as u16).to_le_bytes());
                    c |= patch_field(&task_fm, &mut fdata, rec, T_PERCENT_WORK, &(pct as u16).to_le_bytes());
                }
                c |= patch_field(&task_fm, &mut fdata, rec, T_ACTUAL_DURATION, &(actual as i32).to_le_bytes());
                c |= patch_field(&task_fm, &mut fdata, rec, T_REMAINING_DURATION, &((dur - actual) as i32).to_le_bytes());
                c |= patch_field(&task_fm, &mut fdata, rec, T_ACTUAL_START, &timestamp_bytes(cur_act[ti].0));
                c |= patch_field(&task_fm, &mut fdata, rec, T_ACTUAL_FINISH, &timestamp_bytes(cur_act[ti].1));
            }
            fixed_changed |= c;
            touched |= c;
          }
        }
        if touched { tasks_changed += 1; }
    }
    if base.name != cur.name && !cur.name.trim().is_empty() { tvar.set(0, T_NAME, Some(&utf16_bytes(&cur.name))); }

    // Assignments
    let (ameta, mut adata) = (f.read_req("TBkndAssn/FixedMeta")?, f.read_req("TBkndAssn/FixedData")?);
    let mut assn_at = HashMap::new();
    if let (Some(ot), Some(or)) = (assn_fm.off0(A_TASK), assn_fm.off0(A_RES)) {
        for (meta, (s0, s1)) in fixed_items(&ameta, &adata) {
            if meta.first().is_some_and(|b| *b != 0) { continue; }
            if let (Some(t), Some(r)) = (i32_at(&adata[s0..s1], ot), i32_at(&adata[s0..s1], or)) { assn_at.entry((t, r)).or_insert((s0, s1)); }
        }
    }
    let mut assn_changed = false;
    let res_by: HashMap<u32, &Resource> = cur.resources.iter().map(|r| (r.uid, r)).collect();
    for (a, b) in base.tasks.iter().zip(&cur.tasks) {
        for nb in &b.assignments {
            if a.assignments.iter().find(|x| x.res == nb.res).is_some_and(|o| o.units == nb.units && o.work == nb.work) && a.percent == b.percent { continue; }
            let &rec = assn_at.get(&(b.uid as i32, nb.res as i32)).ok_or_else(|| format!("The assignment of task {} can't be found in the .mpp file.", b.name))?;
            let (kind, cost) = res_by.get(&nb.res).map_or((ResKind::Work, 0.0), |r| (r.kind, if r.kind == ResKind::Cost { r.cost_per_use } else { r.assignment_cost(nb.units, nb.work) }));
            let work = if kind == ResKind::Work { nb.work as f64 } else { 0.0 };
            let actual = work * b.percent.min(100) as f64 / 100.0;
            for (field, v) in [(A_UNITS, nb.units * 10000.0), (A_WORK, work * 1000.0), (A_ACTUAL_WORK, actual * 1000.0), (A_REMAINING_WORK, (work - actual) * 1000.0), (A_COST, cost * 100.0)] {
                assn_changed |= patch_field(&assn_fm, &mut adata, rec, field, &v.to_le_bytes());
            }
        }
    }

    // Resources
    let (rmeta, mut rdata) = (f.read_req("TBkndRsc/FixedMeta")?, f.read_req("TBkndRsc/FixedData")?);
    let mut rfixed_changed = false;
    if base.resources.iter().zip(&cur.resources).any(|(a, b)| a.rate != b.rate || a.max_units != b.max_units || a.cost_per_use != b.cost_per_use) {
        let ou = res_fm.off0(R_UID).ok_or("This .mpp file has a layout where people's rates can't be updated.")?;
        let mut res_at = HashMap::new();
        for (s0, s1) in fixed_ranges(&rmeta, &rdata) { if let Some(u) = i32_at(&rdata[s0..s1], ou) { res_at.entry(u).or_insert((s0, s1)); } }
        for (a, b) in base.resources.iter().zip(&cur.resources) {
            if a.rate == b.rate && a.max_units == b.max_units && a.cost_per_use == b.cost_per_use { continue; }
            let &rec = res_at.get(&(b.uid as i32)).ok_or_else(|| format!("{} can't be found in the .mpp file.", b.name))?;
            for (field, v) in [(R_RATE, b.rate), (R_MAX_UNITS, b.max_units * 10000.0), (R_COST_PER_USE, b.cost_per_use * 100.0)] {
                rfixed_changed |= patch_field(&res_fm, &mut rdata, rec, field, &v.to_le_bytes());
            }
        }
    }
    let mut rvar = VarTable::parse(&f.read_req("TBkndRsc/VarMeta")?, &f.read_req("TBkndRsc/Var2Data")?, 0x0C40)?;
    let mut res_changed = 0;
    for (a, b) in base.resources.iter().zip(&cur.resources) {
        let mut touched = a.rate != b.rate || a.max_units != b.max_units || a.cost_per_use != b.cost_per_use;
        for (field, va, vb) in [(R_NAME, &a.name, &b.name), (R_INITIALS, &a.initials, &b.initials), (R_GROUP, &a.group, &b.group)] {
            if va != vb { rvar.set(b.uid as i32, field, (!vb.is_empty()).then(|| utf16_bytes(vb)).as_deref()); touched = true; }
        }
        if touched { res_changed += 1; }
    }

    if fixed_changed { f.write("TBkndTask/FixedData", &fdata)?; }
    if assn_changed { f.write("TBkndAssn/FixedData", &adata)?; }
    if rfixed_changed { f.write("TBkndRsc/FixedData", &rdata)?; }
    if tvar.changed { f.write("TBkndTask/Var2Data", &tvar.data)?; f.write("TBkndTask/VarMeta", &tvar.meta_bytes())?; }
    if rvar.changed { f.write("TBkndRsc/Var2Data", &rvar.data)?; f.write("TBkndRsc/VarMeta", &rvar.meta_bytes())?; }
    let written = f.into_bytes()?;

    // Read-back verification
    let back = crate::mpp::read_mpp_bytes(written.clone(), "check").map_err(|e| format!("The updated file didn't read back correctly, so nothing was saved ({e})."))?;
    let mut diff = vec![];
    if back.tasks.len() != cur.tasks.len() { diff.push(format!("{} tasks instead of {}", back.tasks.len(), cur.tasks.len())); }
    for (x, y) in back.tasks.iter().zip(&cur.tasks) {
        let cv = |p: &Project, t: &Task, f: &CustomField| p.custom_fields.iter().position(|g| g.field_id == f.field_id).and_then(|k| t.custom.get(k)).map(|s| s.trim().to_string()).unwrap_or_default();
        let asg = |t: &Task| { let mut v: Vec<_> = t.assignments.iter().map(|a| (a.res, (a.units * 1000.0).round() as i64, a.work)).collect(); v.sort(); v };
        for (what, bad) in [
            ("id", x.uid != y.uid), ("name", x.name != y.name), ("% complete", x.percent != y.percent), ("duration", x.duration != y.duration),
            ("constraint", x.constraint_type != y.constraint_type || x.constraint != y.constraint), ("deadline", x.deadline != y.deadline),
            ("priority", x.priority != y.priority), ("actual start", !y.summary && x.actual_start != y.actual_start),
            ("actual finish", !y.summary && x.actual_finish != y.actual_finish), ("assignments", asg(x) != asg(y)),
            ("notes", x.notes.trim() != y.notes.trim()), ("custom fields", cur.custom_fields.iter().any(|f| cv(&back, x, f) != cv(cur, y, f))),
        ] { if bad && diff.len() < 3 { diff.push(format!("{what} of \"{}\"", y.name)); } }
    }
    if back.resources.len() != cur.resources.len() { diff.push(format!("{} people instead of {}", back.resources.len(), cur.resources.len())); }
    for (x, y) in back.resources.iter().zip(&cur.resources) {
        if (x.uid != y.uid || x.name != y.name || (!y.initials.is_empty() && x.initials != y.initials) || x.group != y.group || x.rate != y.rate || (x.max_units - y.max_units).abs() > 1e-9 || x.cost_per_use != y.cost_per_use) && diff.len() < 3 {
            diff.push(format!("details of {}", y.name));
        }
    }
    if !diff.is_empty() {
        return Err(format!("The updated file didn't read back the same as the plan ({}), so nothing was saved. Use \"Save as\" and pick Project XML instead.", diff.join("; ")));
    }
    Ok((written, tasks_changed, res_changed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpp::{patch_stream, read_mpp, read_mpp_bytes};
    use crate::mppbuild::{build_mpp, Template};
    use crate::xmlio::tests::{full_project, not_plan_data};
    use serde_json::Value;

    fn trim(v: &Value) -> Value {
        match v.as_array() {
            Some(l) if !l.is_empty() && l.iter().all(|x| x.is_string()) => Value::from(l[..l.iter().rposition(|s| s != "").map_or(0, |i| i + 1)].to_vec()),
            _ => v.clone(),
        }
    }

    #[test]
    fn every_saved_field_is_written_to_mpp_or_reported() {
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
        let mut changes = vec![];
        let leaf = base.tasks.iter().position(|t| !t.summary).unwrap();
        for (list, ty, i) in [("tasks", "Task", leaf), ("resources", "Resource", 0)] {
            for (k, v) in b[list][i].as_object().unwrap().iter().filter(|(k, _)| !not_plan_data(ty, k)) {
                if let Some(new) = donor[list].as_array().unwrap().iter().map(|x| &x[k]).find(|x| trim(x) != trim(v)) {
                    changes.push((format!("{ty}.{k}"), format!("/{list}/{i}/{k}"), new.clone()));
                }
            }
        }
        for (k, v) in b.as_object().unwrap().iter().filter(|(k, _)| !not_plan_data("Project", k) && *k != "tasks" && *k != "resources") {
            if trim(&donor[k]) != trim(v) { changes.push((format!("Project.{k}"), format!("/{k}"), donor[k].clone())); }
        }
        let mut silent = vec![];
        for (name, at, new) in changes {
            let mut j = b.clone();
            *j.pointer_mut(&at).unwrap() = new;
            let Ok(mut cur) = serde_json::from_value::<Project>(j) else { continue };
            cur.schedule();
            if !unsupported_changes(&base, &cur).is_empty() { continue; }
            let out = dir.join("out.mpp");
            if let Err(e) = write_mpp(&src, &out, &base, &cur) {
                let field = name.rsplit('.').next().unwrap().replace('_', " ");
                if !e.to_lowercase().contains(&field) { silent.push(format!("{name}: refused for another reason ({e})")); }
                continue;
            }
            let (back, want) = (serde_json::to_value(read_mpp(&out).unwrap()).unwrap(), serde_json::to_value(&cur).unwrap());
            let (w, g) = (trim(want.pointer(&at).unwrap()), back.pointer(&at).map(trim).unwrap_or(Value::Null));
            if w != g && !(name == "Task.manual_start" && cur.tasks[leaf].mode == TaskMode::Auto) {
                silent.push(format!("{name}: saved {w}, read back {g}"));
            }
        }
        assert!(silent.is_empty(), "a .mpp save drops these changes without reporting them:\n{}", silent.join("\n"));
    }

    #[test]
    fn deleted_task_records_are_not_written_to() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        let built = build_mpp(Template::Seed, &p).unwrap();
        let leaf = p.tasks.iter().position(|t| !t.summary).unwrap();
        let uid = p.tasks[leaf].uid as i32;
        let mut mf = MppFile::open_114(built.clone(), "114").unwrap();
        let (meta, data) = (mf.read("TBkndTask/FixedMeta").unwrap(), mf.read("TBkndTask/FixedData").unwrap());
        let (isz, offs) = crate::mpp::fixed_layout(&meta, &data).unwrap();
        let k = offs.iter().position(|&o| i32_at(&data, o) == Some(uid)).unwrap();
        let (a, b) = fixed_ranges(&meta, &data)[k];
        let (rec, at) = (data[a..b].to_vec(), data.len() as u32);
        let file = patch_stream(built, "TBkndTask/FixedData", |d| d.extend(&rec));
        let file = patch_stream(file, "TBkndTask/FixedMeta", |m| {
            let mut item = m[16 + k * isz..16 + (k + 1) * isz].to_vec();
            item[4..8].copy_from_slice(&at.to_le_bytes());
            m[16 + k * isz] |= 2;
            m.extend(item);
            let n = u32_at(m, 8).unwrap() + 1;
            m[8..12].copy_from_slice(&n.to_le_bytes());
            m[12..16].copy_from_slice(&(at + rec.len() as u32).to_le_bytes());
        });
        let file = patch_stream(file, "TBkndTask/Fixed2Meta", |m| {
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
        let r = try_save(&|r| { r.initials = "XY".into(); r.group = "Crew".into(); r.name = " Spaced ".into(); }).unwrap();
        assert_eq!((r.initials.as_str(), r.group.as_str(), r.name.as_str()), ("XY", "Crew", " Spaced "));
    }

    #[test]
    fn saving_into_a_damaged_container_doesnt_crash() {
        let bytes = miniz_oxide::inflate::decompress_to_vec_zlib(include_bytes!("../tests/fixtures/damaged/minifat-past-mini-stream.mpp.zlib")).unwrap();
        assert!(cfb::CompoundFile::open_strict(std::io::Cursor::new(&bytes[..])).is_err());
        let base = read_mpp_bytes(bytes.clone(), "damaged").unwrap();
        let mut cur = base.clone();
        let i = cur.tasks.iter().position(|t| !t.summary).unwrap();
        cur.tasks[i].name = "Renamed".into();
        cur.schedule();
        let rebuilt = build_mpp(Template::Original(&bytes, &base), &cur);
        assert!(matches!(rebuilt, Ok(_) | Err(crate::mppbuild::BuildError::Template(_))), "{:?}", rebuilt.err().map(String::from));
        if unsupported_changes(&base, &cur).is_empty() { let _ = write_mpp_bytes(bytes.clone(), &base, &cur); }
        let dir = std::env::temp_dir().join(format!("plandeck-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, out) = (dir.join("damaged.mpp"), dir.join("saved.mpp"));
        std::fs::write(&src, &bytes).unwrap();
        let back = crate::files::save_mpp(&cur, &out, Some((&src, &base, None))).map(|_| read_mpp(&out));
        let _ = std::fs::remove_dir_all(&dir);
        match back {
            Ok(back) => assert_eq!(back.unwrap().tasks[i].name, "Renamed"),
            Err(e) => assert!(e.contains("can't be updated"), "{e}"),
        }
    }
}
