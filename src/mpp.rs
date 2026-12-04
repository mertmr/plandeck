//! Reader for Microsoft Project .mpp files (Project 2000 – current, i.e. MPP9, MPP12 and MPP14).
//!
//! The .mpp format is an OLE2 compound document. Inside a storage named "   19", "   112" or
//! "   114" there are tables (TBkndTask, TBkndRsc, TBkndAssn, TBkndCons ...), each made of
//! a fixed-size record area (FixedMeta + FixedData) and a variable data area (VarMeta + Var2Data).
//! The project "Props" stream holds a field map that tells where each field lives.
//! The layout was worked out from public sample files and their XML exports.

use crate::model::*;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::Path;

pub(crate) const FIELD_MAP_TASK: [u32; 2] = [50331668, 131092];
pub(crate) const FIELD_MAP_RES: [u32; 2] = [50331669, 131093];

// Field identifiers (low 16 bits of the Project field id).
const F_TASK_UID: u16 = 86;
const F_TASK_ID: u16 = 23;
const F_TASK_NAME: u16 = 14;
const F_TASK_DURATION: u16 = 29;
const F_TASK_START: u16 = 35;
const F_TASK_FINISH: u16 = 36;
const F_TASK_PERCENT: u16 = 32;
const F_TASK_OUTLINE: u16 = 249;
const F_RES_NAME: u16 = 1;
const F_RES_INITIALS: u16 = 2;
const F_RES_GROUP: u16 = 3;

// Project properties ("Props" stream keys).
const PROP_CALENDAR_NAME: u32 = 37748750;
const PROP_CURRENCY_SYMBOL: u32 = 37748752;
const PROP_MINUTES_PER_DAY: u32 = 37748765;
const PROP_STATUS_DATE: u32 = 37748805;

// Calendar variable data keys.
const CAL_NAME: u16 = 1;
const CAL_DATA: u16 = 8;

#[derive(Default, Debug)]
pub(crate) struct FieldMap {
    /// field id -> (block, offset) for fixed data
    pub fixed: HashMap<u16, (u8, usize)>,
    /// field id -> var data key (used by the older 8-byte VarMeta)
    pub var: HashMap<u16, u16>,
}

pub(crate) fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
pub(crate) fn i32_at(b: &[u8], o: usize) -> Option<i32> {
    b.get(o..o + 4).map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
pub(crate) fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    i32_at(b, o).map(|v| v as u32)
}

pub(crate) fn epoch() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(1983, 12, 31).unwrap().and_hms_opt(0, 0, 0).unwrap()
}

/// Timestamp: low u16 = time of day in tenths of minutes, high u16 = days since 1983-12-31.
fn timestamp_at(b: &[u8], o: usize) -> Option<NaiveDateTime> {
    let t = u16_at(b, o)?;
    let d = u16_at(b, o + 2)?;
    if d == 0 || d == 0xFFFF || d < 100 {
        return None;
    }
    let t = if t == 0xFFFF { 0 } else { t };
    Some(epoch() + Duration::days(d as i64) + Duration::seconds(t as i64 * 6))
}

/// Working minutes in a day as set in the file ("Hours per day"); durations are stored in
/// working time, so they are scaled to PlanDeck's 8-hour day to keep the same day counts.
pub(crate) fn minutes_per_day(props: &HashMap<u32, Vec<u8>>) -> i64 {
    props.get(&PROP_MINUTES_PER_DAY).and_then(|b| i32_at(b, 0)).map(|m| m as i64).filter(|m| (60..=1440).contains(m)).unwrap_or(DAY_MIN)
}

/// A stored duration (tenths of a minute) in PlanDeck minutes.
pub(crate) fn tenths_to_min(tenths: i64, mpd: i64) -> i64 {
    (tenths as f64 * DAY_MIN as f64 / (mpd as f64 * 10.0)).round() as i64
}

/// PlanDeck minutes as a stored duration (tenths of a minute).
pub(crate) fn min_to_tenths(min: i64, mpd: i64) -> i64 {
    (min as f64 * mpd as f64 * 10.0 / DAY_MIN as f64).round() as i64
}

pub(crate) fn utf16_string(b: &[u8]) -> String {
    let mut v = Vec::with_capacity(b.len() / 2);
    for c in b.chunks_exact(2) {
        let u = u16::from_le_bytes([c[0], c[1]]);
        if u == 0 {
            break;
        }
        v.push(u);
    }
    String::from_utf16_lossy(&v).trim().to_string()
}

pub(crate) fn parse_props(b: &[u8]) -> HashMap<u32, Vec<u8>> {
    let mut m = HashMap::new();
    if b.len() < 16 {
        return m;
    }
    let count = u16_at(b, 12).unwrap_or(0) as usize;
    let mut i = 16;
    while m.len() < count && i + 12 <= b.len() {
        let size = i32_at(b, i).unwrap_or(0);
        let key = u32_at(b, i + 4).unwrap_or(0);
        i += 12;
        if size < 1 || i + size as usize > b.len() {
            break;
        }
        m.insert(key, b[i..i + size as usize].to_vec());
        i += size as usize;
        if size % 2 != 0 {
            i += 1;
        }
    }
    m
}

pub(crate) fn parse_field_map(b: &[u8], prefix: u32) -> FieldMap {
    let mut fm = FieldMap::default();
    let mut block: u8 = 0;
    let mut last = 0usize;
    let mut i = 0;
    while i + 28 <= b.len() {
        let off = u16_at(b, i + 4).unwrap_or(0xFFFF);
        let vk = b[i + 6] as u16;
        let ft = u32_at(b, i + 12).unwrap_or(0);
        if off != 0xFFFF {
            if (off as usize) < last {
                block = block.saturating_add(1);
            }
            last = off as usize;
        }
        if ft >> 16 == prefix {
            let id = (ft & 0xFFFF) as u16;
            if off != 0xFFFF {
                fm.fixed.entry(id).or_insert((block, off as usize));
            } else if vk != 0 {
                fm.var.entry(id).or_insert(vk);
            }
        }
        i += 28;
    }
    fm
}

/// Variable data: uid -> (key -> bytes). `wide` tells whether keys are field ids (12-byte entries).
struct VarData {
    map: HashMap<i32, HashMap<u16, Vec<u8>>>,
    wide: bool,
}

fn parse_var(meta: &[u8], data: &[u8]) -> VarData {
    let mut vd = VarData { map: HashMap::new(), wide: true };
    if meta.len() < 24 || u32_at(meta, 0) != Some(0xFADFADBA) {
        return vd;
    }
    let n = u32_at(meta, 8).unwrap_or(0) as usize;
    if n == 0 {
        return vd;
    }
    let es = (meta.len() - 24) / n;
    let es = if es >= 12 { 12 } else { 8 };
    vd.wide = es == 12;
    for k in 0..n {
        let e = 24 + k * es;
        if e + es > meta.len() {
            break;
        }
        let (uid, off, typ) = if es == 12 {
            (i32_at(meta, e).unwrap(), u32_at(meta, e + 4).unwrap() as usize, u16_at(meta, e + 8).unwrap())
        } else {
            let raw = u32_at(meta, e).unwrap();
            ((raw & 0x00FF_FFFF) as i32, u32_at(meta, e + 4).unwrap() as usize, (raw >> 24) as u16)
        };
        let Some(size) = i32_at(data, off) else { continue };
        if size < 0 || off + 4 + size as usize > data.len() {
            continue;
        }
        vd.map.entry(uid).or_default().insert(typ, data[off + 4..off + 4 + size as usize].to_vec());
    }
    vd
}

/// Split FixedData into records using FixedMeta.
fn parse_fixed(meta: &[u8], data: &[u8]) -> Vec<Vec<u8>> {
    fixed_ranges(meta, data).into_iter().map(|(a, b)| data[a..b].to_vec()).collect()
}

/// Byte ranges of the FixedData records described by FixedMeta.
pub(crate) fn fixed_ranges(meta: &[u8], data: &[u8]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    if meta.len() < 16 || u32_at(meta, 0) != Some(0xFADFADBA) {
        return out;
    }
    let declared = u32_at(meta, 8).unwrap_or(0) as usize;
    let body = meta.len() - 16;
    let offsets = |isz: usize| -> Vec<usize> {
        (0..body / isz).map(|k| u32_at(meta, 16 + k * isz + 4).unwrap_or(0) as usize).collect()
    };
    // Item offsets must all point inside the data and mostly run upwards.
    let plausible = |offs: &[usize]| -> bool {
        if offs.is_empty() || offs.iter().any(|&o| o > data.len()) {
            return false;
        }
        let ups = offs.windows(2).filter(|w| w[1] >= w[0]).count();
        ups * 10 >= offs.len().saturating_sub(1) * 6
    };
    // The declared item count is not always accurate (newer files often hold a few more
    // items than declared), so fall back to finding the item size that fits the stream.
    let mut best: Option<(usize, Vec<usize>)> = None;
    if declared > 0 && body % declared == 0 && body / declared >= 8 {
        let offs = offsets(body / declared);
        if plausible(&offs) {
            best = Some((body / declared, offs));
        }
    }
    if best.is_none() {
        let mut found: Option<(usize, usize, Vec<usize>)> = None;
        for isz in 8..=128usize {
            if body % isz != 0 {
                continue;
            }
            let offs = offsets(isz);
            if !plausible(&offs) {
                continue;
            }
            let dist = offs.len().abs_diff(declared);
            if found.as_ref().map_or(true, |f| dist < f.0) {
                found = Some((dist, isz, offs));
            }
        }
        best = found.map(|(_, isz, offs)| (isz, offs));
    }
    let Some((_, offs)) = best else {
        return out;
    };
    let mut sorted = offs.clone();
    sorted.sort();
    sorted.dedup();
    for &o in &offs {
        if o >= data.len() {
            continue;
        }
        let next = sorted.iter().copied().find(|&x| x > o).unwrap_or(data.len()).min(data.len());
        out.push((o, next));
    }
    out
}

struct Ole {
    file: cfb::CompoundFile<std::fs::File>,
}

impl Ole {
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let mut s = self.file.open_stream(path).ok()?;
        let mut v = vec![];
        s.read_to_end(&mut v).ok()?;
        Some(v)
    }
}

pub fn read_mpp(path: &Path) -> Result<Project, String> {
    let file = cfb::open(path).map_err(|e| format!("This file is not a readable .mpp file ({e})."))?;
    let mut ole = Ole { file };
    let mut dir = None;
    let mut names = vec![];
    for e in ole.file.read_root_storage() {
        names.push(e.name().to_string());
        let n = e.name().trim();
        if e.is_storage() && (n == "114" || n == "112" || n == "19") {
            dir = Some(e.name().to_string());
        }
    }
    let Some(dir) = dir else {
        if names.iter().any(|n| n.trim() == "18") {
            return Err("This .mpp file was saved by Project 98, which is too old to be read. Save it in a newer format first.".into());
        }
        return Err("This file doesn't look like a project file (no project data found inside).".into());
    };
    let version = match dir.trim() {
        "114" => "MPP (Project 2010 or later)",
        "112" => "MPP (Project 2007)",
        _ => "MPP (Project 2000-2003)",
    };
    let p = |s: &str| format!("/{}/{}", dir, s);

    let props = ole.read(&p("Props")).map(|b| parse_props(&b)).unwrap_or_default();
    let task_fm = FIELD_MAP_TASK
        .iter()
        .find_map(|k| props.get(k))
        .map(|b| parse_field_map(b, 0x0B40))
        .unwrap_or_default();
    let res_fm = FIELD_MAP_RES
        .iter()
        .find_map(|k| props.get(k))
        .map(|b| parse_field_map(b, 0x0C40))
        .unwrap_or_default();

    let mpd = minutes_per_day(&props);
    let holidays = read_holidays(&mut ole, &dir, &props);
    let is_old = dir.trim() == "19";
    let fixed_off = |id: u16, d9: usize, d14: usize| -> usize {
        match task_fm.fixed.get(&id) {
            Some((0, o)) => *o,
            _ => {
                if is_old {
                    d9
                } else {
                    d14
                }
            }
        }
    };
    let off_uid = fixed_off(F_TASK_UID, 0, 0);
    let off_id = fixed_off(F_TASK_ID, 4, 4);
    let off_dur = fixed_off(F_TASK_DURATION, 60, 42);
    let off_start = fixed_off(F_TASK_START, 88, 64);
    let off_finish = fixed_off(F_TASK_FINISH, 92, 68);
    let off_pct = fixed_off(F_TASK_PERCENT, 122, 90);
    let off_outline = fixed_off(F_TASK_OUTLINE, 40, 40);

    // --- tasks ---
    let tvar = parse_var(
        &ole.read(&p("TBkndTask/VarMeta")).unwrap_or_default(),
        &ole.read(&p("TBkndTask/Var2Data")).unwrap_or_default(),
    );
    let name_key = if tvar.wide { F_TASK_NAME } else { task_fm.var.get(&F_TASK_NAME).copied().unwrap_or(11) };
    let name_key = pick_text_key(&tvar, name_key);
    let tfixed = parse_fixed(
        &ole.read(&p("TBkndTask/FixedMeta")).unwrap_or_default(),
        &ole.read(&p("TBkndTask/FixedData")).unwrap_or_default(),
    );
    let need = [off_uid, off_id, off_dur, off_start, off_finish, off_outline].iter().max().copied().unwrap_or(0) + 4;

    struct Raw {
        uid: u32,
        id: i32,
        name: String,
        start: Option<NaiveDateTime>,
        finish: Option<NaiveDateTime>,
        dur: i64,
        pct: u8,
        level: u32,
    }
    let mut raws: BTreeMap<u32, Raw> = BTreeMap::new();
    let mut project_title = String::new();
    for rec in &tfixed {
        if rec.len() < need {
            continue;
        }
        let uid = i32_at(rec, off_uid).unwrap_or(-1);
        if !(0..10_000_000).contains(&uid) {
            continue;
        }
        let name = tvar
            .map
            .get(&uid)
            .and_then(|m| m.get(&name_key))
            .map(|b| utf16_string(b))
            .unwrap_or_default();
        if uid == 0 {
            project_title = name;
            continue;
        }
        let start = timestamp_at(rec, off_start);
        let finish = timestamp_at(rec, off_finish);
        if start.is_none() && name.is_empty() {
            continue; // blank ("null") row
        }
        let dur_tenths = i32_at(rec, off_dur).unwrap_or(0).max(0) as i64;
        let level = u16_at(rec, off_outline).unwrap_or(1) as u32;
        let pct = u16_at(rec, off_pct).unwrap_or(0).min(100) as u8;
        let id = i32_at(rec, off_id).unwrap_or(uid);
        raws.insert(uid as u32, Raw { uid: uid as u32, id, name, start, finish, dur: tenths_to_min(dur_tenths, mpd), pct, level: level.clamp(1, 60) });
    }
    if raws.is_empty() {
        return Err("No tasks could be read from this .mpp file. It may be password protected or use an unsupported layout.".into());
    }
    let mut list: Vec<Raw> = raws.into_values().collect();
    list.sort_by_key(|r| (r.id, r.uid));

    let min_start = list.iter().filter_map(|r| r.start).min().map(|d| d.date()).unwrap_or_else(|| chrono::Local::now().date_naive());
    let mut proj = Project::new_blank(min_start);
    proj.start = min_start;
    proj.name = if project_title.is_empty() {
        path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Project".into())
    } else {
        project_title
    };
    proj.source = version.into();
    proj.holidays = holidays;
    if let Some(c) = props.get(&PROP_CURRENCY_SYMBOL).map(|b| utf16_string(b)).filter(|c| !c.is_empty() && c.chars().count() <= 5) {
        proj.currency = c;
    }
    proj.status_date = props.get(&PROP_STATUS_DATE).and_then(|b| timestamp_at(b, 0)).map(|d| d.date());
    for r in &list {
        let mut t = Task::new(r.uid, if r.name.is_empty() { "(unnamed task)" } else { &r.name }, r.dur);
        t.level = r.level;
        t.percent = r.pct;
        t.constraint = r.start;
        if r.dur == 0 {
            t.milestone = true;
        }
        let _ = r.finish;
        proj.tasks.push(t);
    }
    proj.normalize_levels();

    // --- task notes (stored as RTF) ---
    let notes_key = if tvar.wide { Some(15u16) } else { task_fm.var.get(&15).copied() };
    if let Some(nk) = notes_key {
        for t in proj.tasks.iter_mut() {
            if let Some(b) = tvar.map.get(&(t.uid as i32)).and_then(|m| m.get(&nk)) {
                if b.starts_with(b"{\\rtf") {
                    t.notes = rtf_to_text(b);
                }
            }
        }
    }

    // --- custom task fields the project manager named (e.g. "Planned % Complete") ---
    if tvar.wide {
        let tprops = ole.read(&p("TBkndTask/Props")).map(|b| parse_props(&b)).unwrap_or_default();
        if let Some(defs) = tprops.get(&0x0440_0001) {
            for (id, alias) in parse_custom_aliases(defs) {
                let vals: Vec<Option<&Vec<u8>>> = proj.tasks.iter().map(|t| tvar.map.get(&(t.uid as i32)).and_then(|m| m.get(&id))).collect();
                let present: Vec<&Vec<u8>> = vals.iter().flatten().copied().collect();
                if present.is_empty() {
                    continue;
                }
                let numeric = present.iter().all(|b| b.len() == 8 && looks_like_number(b));
                let k = proj.custom_fields.len();
                proj.custom_fields.push(CustomField { name: alias, field: field_label(id), field_id: 0x0B40_0000 + id as u32, numeric });
                for (row, v) in vals.into_iter().enumerate() {
                    let text = match v {
                        None => String::new(),
                        Some(b) if numeric => fmt_custom_number(f64::from_le_bytes(b[..8].try_into().unwrap())),
                        Some(b) => utf16_string(b),
                    };
                    proj.set_custom_value(row, k, text);
                }
            }
        }
    }

    let task_uids: HashSet<u32> =proj.tasks.iter().map(|t| t.uid).collect();

    // --- links ---
    let cons = parse_fixed(
        &ole.read(&p("TBkndCons/FixedMeta")).unwrap_or_default(),
        &ole.read(&p("TBkndCons/FixedData")).unwrap_or_default(),
    );
    // Two record layouts exist: older files keep the lag units at 14 and the lag at 16,
    // files from newer versions keep the lag at 14 and the units at 18. Decide per file.
    let is_unit = |u: u16| (3..=12).contains(&u) || u == 19 || u == 20;
    let (mut old_votes, mut new_votes) = (0, 0);
    for rec in cons.iter().filter(|r| r.len() >= 20) {
        let a = u16_at(rec, 14).unwrap_or(0);
        let b = u16_at(rec, 18).unwrap_or(0);
        if is_unit(a) && (b == 0 || b == 0xFFFF) {
            old_votes += 1;
        }
        if is_unit(b) {
            new_votes += 1;
        }
    }
    let lag_at = if new_votes > old_votes { 14 } else { 16 };
    let mut seen_links = HashSet::new();
    for rec in &cons {
        if rec.len() < 20 {
            continue;
        }
        let pred = i32_at(rec, 4).unwrap_or(-1);
        let succ = i32_at(rec, 8).unwrap_or(-1);
        let kind = u16_at(rec, 12).unwrap_or(1);
        let lag = tenths_to_min(i32_at(rec, lag_at).unwrap_or(0) as i64, mpd);
        if pred < 1 || succ < 1 || kind > 3 || pred == succ {
            continue;
        }
        let (pred, succ) = (pred as u32, succ as u32);
        if !task_uids.contains(&pred) || !task_uids.contains(&succ) || !seen_links.insert((pred, succ)) {
            continue;
        }
        if let Some(i) = proj.index_of_uid(succ) {
            proj.tasks[i].preds.push(Link { pred, kind: LinkType::from_ms(kind as i64), lag });
        }
    }
    // Remove links that would form loops (defensive).
    let mut k = 0;
    while k < proj.tasks.len() {
        let links = std::mem::take(&mut proj.tasks[k].preds);
        for l in links {
            let succ_uid = proj.tasks[k].uid;
            if !proj.creates_cycle(l.pred, succ_uid) {
                proj.tasks[k].preds.push(l);
            }
        }
        k += 1;
    }

    // --- resources ---
    let rvar = parse_var(
        &ole.read(&p("TBkndRsc/VarMeta")).unwrap_or_default(),
        &ole.read(&p("TBkndRsc/Var2Data")).unwrap_or_default(),
    );
    let rkey = |id: u16, dflt: u16| -> u16 {
        if rvar.wide {
            id
        } else {
            res_fm.var.get(&id).copied().unwrap_or(dflt)
        }
    };
    let rname_key = rkey(F_RES_NAME, 1);
    let rinit_key = rkey(F_RES_INITIALS, 2);
    let rgroup_key = rkey(F_RES_GROUP, 3);
    let rfixed = parse_fixed(
        &ole.read(&p("TBkndRsc/FixedMeta")).unwrap_or_default(),
        &ole.read(&p("TBkndRsc/FixedData")).unwrap_or_default(),
    );
    let mut res_uids_in_fixed: Vec<i32> = rfixed.iter().filter(|r| r.len() >= 8).filter_map(|r| i32_at(r, 0)).filter(|u| *u > 0).collect();
    if res_uids_in_fixed.is_empty() {
        res_uids_in_fixed = rvar.map.keys().copied().filter(|u| *u > 0).collect();
    }
    res_uids_in_fixed.sort();
    res_uids_in_fixed.dedup();
    for uid in res_uids_in_fixed {
        let Some(m) = rvar.map.get(&uid) else { continue };
        let name = m.get(&rname_key).map(|b| utf16_string(b)).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let mut r = Resource::new(uid as u32, &name);
        if let Some(i) = m.get(&rinit_key).map(|b| utf16_string(b)) {
            if !i.is_empty() && i.chars().count() <= 10 {
                r.initials = i;
            }
        }
        if let Some(g) = m.get(&rgroup_key).map(|b| utf16_string(b)) {
            if g.chars().count() <= 60 {
                r.group = g;
            }
        }
        proj.resources.push(r);
    }
    let res_uids: HashSet<u32> = proj.resources.iter().map(|r| r.uid).collect();

    // --- assignments ---
    let afixed = parse_fixed(
        &ole.read(&p("TBkndAssn/FixedMeta")).unwrap_or_default(),
        &ole.read(&p("TBkndAssn/FixedData")).unwrap_or_default(),
    );
    let mut seen_assn = HashSet::new();
    for rec in &afixed {
        if rec.len() < 100 {
            continue;
        }
        let tu = i32_at(rec, 4).unwrap_or(-1);
        let ru = i32_at(rec, 8).unwrap_or(-1);
        if tu < 1 || ru < 1 {
            continue;
        }
        let (tu, ru) = (tu as u32, ru as u32);
        if !task_uids.contains(&tu) || !res_uids.contains(&ru) || !seen_assn.insert((tu, ru)) {
            continue;
        }
        if let Some(i) = proj.index_of_uid(tu) {
            proj.tasks[i].resources.push(ru);
        }
    }

    proj.next_uid = proj.tasks.iter().map(|t| t.uid).max().unwrap_or(0) + 1;
    proj.next_res_uid = proj.resources.iter().map(|r| r.uid).max().unwrap_or(0) + 1;
    proj.relax_import_constraints();
    // Summary tasks are computed from their children.
    for t in proj.tasks.iter_mut() {
        if t.summary {
            t.milestone = false;
        }
    }
    proj.schedule();
    Ok(proj)
}

/// Plain text from a note stored as RTF (unknown groups such as font tables are skipped).
pub fn rtf_to_text(b: &[u8]) -> String {
    let src = String::from_utf8_lossy(b).to_string();
    if !src.starts_with("{\\rtf") {
        return src.trim_matches(char::from(0)).trim().to_string();
    }
    let turkish = src.contains("\\fcharset162");
    let byte_char = |v: u8| -> char {
        if turkish {
            match v {
                0xD0 => return 'Ğ',
                0xDD => return 'İ',
                0xDE => return 'Ş',
                0xF0 => return 'ğ',
                0xFD => return 'ı',
                0xFE => return 'ş',
                _ => {}
            }
        }
        match v {
            0x80 => '€',
            0x91 | 0x92 => '\'',
            0x93 | 0x94 => '"',
            0x96 | 0x97 => '-',
            _ => v as char,
        }
    };
    let c: Vec<char> = src.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut depth = 0i32;
    let mut skip_depth: Option<i32> = None;
    let mut skip_chars = 0usize;
    while i < c.len() {
        let ch = c[i];
        match ch {
            '{' => {
                depth += 1;
                i += 1;
                // destinations that hold no visible text
                let rest: String = c[i..c.len().min(i + 12)].iter().collect();
                if skip_depth.is_none() && ["\\*", "\\fonttbl", "\\colortbl", "\\stylesheet", "\\info"].iter().any(|k| rest.starts_with(k)) {
                    skip_depth = Some(depth);
                }
            }
            '}' => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth -= 1;
                i += 1;
            }
            '\\' => {
                i += 1;
                if i >= c.len() {
                    break;
                }
                let n = c[i];
                if n == '\'' && i + 2 < c.len() {
                    let hex: String = c[i + 1..i + 3].iter().collect();
                    i += 3;
                    if skip_chars > 0 {
                        skip_chars -= 1;
                    } else if skip_depth.is_none() {
                        if let Ok(v) = u8::from_str_radix(&hex, 16) {
                            out.push(byte_char(v));
                        }
                    }
                    continue;
                }
                if !n.is_ascii_alphabetic() {
                    if skip_depth.is_none() && matches!(n, '\\' | '{' | '}') {
                        out.push(n);
                    }
                    i += 1;
                    continue;
                }
                let s = i;
                while i < c.len() && c[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word: String = c[s..i].iter().collect();
                let ns = i;
                if i < c.len() && c[i] == '-' {
                    i += 1;
                }
                while i < c.len() && c[i].is_ascii_digit() {
                    i += 1;
                }
                let num: Option<i32> = c[ns..i].iter().collect::<String>().parse().ok();
                if i < c.len() && c[i] == ' ' {
                    i += 1;
                }
                if skip_depth.is_some() {
                    continue;
                }
                match word.as_str() {
                    "par" | "line" => out.push('\n'),
                    "tab" => out.push('\t'),
                    "u" => {
                        if let Some(v) = num {
                            let v = if v < 0 { v + 65536 } else { v };
                            if let Some(ch) = char::from_u32(v as u32) {
                                out.push(ch);
                            }
                            skip_chars = 1;
                        }
                    }
                    _ => {}
                }
            }
            '\r' | '\n' | '\0' => i += 1,
            _ => {
                if skip_chars > 0 {
                    skip_chars -= 1;
                } else if skip_depth.is_none() && depth >= 1 {
                    out.push(ch);
                }
                i += 1;
            }
        }
    }
    out.trim().to_string()
}

/// Custom field names: a block length, the block (its own length, a count, then
/// field-type/offset pairs) and zero-terminated UTF-16 names at those offsets.
fn parse_custom_aliases(d: &[u8]) -> Vec<(u16, String)> {
    let mut out = vec![];
    let base = 4;
    let Some(count) = u32_at(d, 8) else { return out };
    for k in 0..(count as usize).min(500) {
        let e = 12 + k * 8;
        let (Some(ft), Some(off)) = (u32_at(d, e), u32_at(d, e + 4)) else { break };
        if ft >> 16 != 0x0B40 {
            continue;
        }
        let start = base + off as usize;
        if start >= d.len() {
            continue;
        }
        let mut end = start;
        while end + 1 < d.len() && !(d[end] == 0 && d[end + 1] == 0) {
            end += 2;
        }
        let name = utf16_string(&d[start..end]);
        if !name.trim().is_empty() && name.chars().count() < 100 {
            out.push(((ft & 0xFFFF) as u16, name));
        }
    }
    out
}

fn looks_like_number(b: &[u8]) -> bool {
    let v = f64::from_le_bytes(b[..8].try_into().unwrap());
    v.is_finite() && (v == 0.0 || (v.abs() >= 1e-9 && v.abs() < 1e15))
}

/// The underlying field name for a task field id, where it is a well-known custom field.
fn field_label(id: u16) -> String {
    task_field_name(id).unwrap_or_else(|| format!("Field {id}"))
}

/// Non-working days of the project calendar, from its exceptions (holidays). The calendar is
/// found by the name the project properties give for it.
fn read_holidays(ole: &mut Ole, dir: &str, props: &HashMap<u32, Vec<u8>>) -> Vec<NaiveDate> {
    let p = |s: &str| format!("/{}/{}", dir, s);
    let var = parse_var(&ole.read(&p("TBkndCal/VarMeta")).unwrap_or_default(), &ole.read(&p("TBkndCal/Var2Data")).unwrap_or_default());
    if !var.wide {
        return vec![]; // Project 2000-2003 keeps exceptions in another layout
    }
    let mut cals: Vec<(i32, String)> = var
        .map
        .iter()
        .filter(|(_, m)| m.contains_key(&CAL_DATA))
        .map(|(u, m)| (*u, m.get(&CAL_NAME).map(|b| utf16_string(b)).unwrap_or_default()))
        .collect();
    cals.sort();
    let wanted = props.get(&PROP_CALENDAR_NAME).map(|b| utf16_string(b)).filter(|s| !s.is_empty());
    let pick = wanted
        .and_then(|w| cals.iter().find(|(_, n)| n.eq_ignore_ascii_case(&w)))
        .or_else(|| cals.iter().find(|(_, n)| n == "Standard"))
        .or_else(|| cals.iter().find(|(_, n)| !n.is_empty() && !n.contains("Project 98")));
    match pick {
        Some((uid, _)) => calendar_holidays(&var.map[uid][&CAL_DATA]),
        None => vec![],
    }
}

/// Calendar data: seven 60-byte day definitions, then an exception count (at 420) and the
/// exceptions, each a 92-byte block (first and last day, occurrences, number of working periods,
/// ..., name length at 88) followed by its name.
fn calendar_holidays(d: &[u8]) -> Vec<NaiveDate> {
    let mut out = vec![];
    let Some(count) = u16_at(d, 420) else { return out };
    let day = |v: u16| epoch().date() + Duration::days(v as i64);
    let mut off = 424;
    for _ in 0..count {
        let (Some(a), Some(b), Some(name_len)) = (u16_at(d, off), u16_at(d, off + 2), u32_at(d, off + 88)) else { break };
        let occurrences = u16_at(d, off + 4).unwrap_or(0) as i64;
        let working_periods = u16_at(d, off + 6).unwrap_or(0);
        off += 92 + (name_len as usize).div_ceil(4) * 4;
        // Working-time exceptions (periods > 0) can't be shown with PlanDeck's fixed hours.
        if working_periods != 0 || a < 100 || b < a || b == 0xFFFF {
            continue;
        }
        let (from, to) = (day(a), day(b));
        let span = (to - from).num_days() + 1;
        if occurrences == span || (occurrences == 0 && span <= 31) {
            out.extend((0..span).map(|k| from + Duration::days(k)));
        } else if from.month() == to.month() && from.day() == to.day() && (to.year() - from.year() + 1) as i64 == occurrences {
            // the same day every year
            out.extend((from.year()..=to.year()).filter_map(|y| NaiveDate::from_ymd_opt(y, from.month(), from.day())));
        }
        // other recurring patterns are left out rather than guessed
    }
    out.retain(|d| !is_weekend(*d));
    out.sort();
    out.dedup();
    out
}

/// If the expected key holds no text, pick the key that most tasks have text for.
fn pick_text_key(vd: &VarData, preferred: u16) -> u16 {
    let has = vd.map.values().filter(|m| m.get(&preferred).map(|b| !utf16_string(b).is_empty()).unwrap_or(false)).count();
    if has > 0 {
        return preferred;
    }
    let mut counts: HashMap<u16, usize> = HashMap::new();
    for m in vd.map.values() {
        for (k, b) in m {
            let s = utf16_string(b);
            if !s.is_empty() && s.chars().all(|c| !c.is_control()) && s.len() < 400 {
                *counts.entry(*k).or_default() += 1;
            }
        }
    }
    counts.into_iter().max_by_key(|(_, c)| *c).map(|(k, _)| k).unwrap_or(preferred)
}
