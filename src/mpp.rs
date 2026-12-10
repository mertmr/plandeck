//! Reader and shared binary primitives for Microsoft Project .mpp files (MPP9, MPP12, MPP14).

use crate::model::*;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Cursor, Read, Write};

pub(crate) const FIELD_MAP_TASK: [u32; 2] = [50331668, 131092];
pub(crate) const FIELD_MAP_RES: [u32; 2] = [50331669, 131093];
pub(crate) const FIELD_MAP_ASSN: [u32; 2] = [50331671, 131095];
pub(crate) const MAX_FIELD_NAME_CHARS: usize = 99;
pub(crate) const COST_RES_BIT: (usize, u8) = (8, 0x10);

pub(crate) mod fid {
    // Task fields (low 16 bits, prefix 0x0B40)
    pub const T_WORK: u16 = 0; pub const T_ACTUAL_WORK: u16 = 2; pub const T_REMAINING_WORK: u16 = 4;
    pub const T_COST: u16 = 5; pub const T_ACTUAL_COST: u16 = 7; pub const T_FIXED_COST: u16 = 8; pub const T_REMAINING_COST: u16 = 10;
    pub const T_NAME: u16 = 14; pub const T_NOTES: u16 = 15; pub const T_WBS: u16 = 16;
    pub const T_CONSTRAINT_TYPE: u16 = 17; pub const T_CONSTRAINT_DATE: u16 = 18;
    pub const T_LEVELING_DELAY: u16 = 20; pub const T_FREE_SLACK: u16 = 21; pub const T_ID: u16 = 23; pub const T_PRIORITY: u16 = 25;
    pub const T_BASELINE_DURATION: u16 = 27; pub const T_ACTUAL_DURATION: u16 = 28; pub const T_DURATION: u16 = 29;
    pub const T_REMAINING_DURATION: u16 = 31; pub const T_PERCENT: u16 = 32; pub const T_PERCENT_WORK: u16 = 33;
    pub const T_START: u16 = 35; pub const T_FINISH: u16 = 36; pub const T_EARLY_START: u16 = 37; pub const T_EARLY_FINISH: u16 = 38;
    pub const T_LATE_START: u16 = 39; pub const T_LATE_FINISH: u16 = 40; pub const T_ACTUAL_START: u16 = 41; pub const T_ACTUAL_FINISH: u16 = 42;
    pub const T_BASELINE_START: u16 = 43; pub const T_BASELINE_FINISH: u16 = 44; pub const T_UID: u16 = 86;
    pub const T_CREATED: u16 = 93; pub const T_RESUME: u16 = 99; pub const T_STOP: u16 = 100; pub const T_TYPE: u16 = 128;
    pub const T_PARENT: u16 = 160; pub const T_BASELINE_DURATION_UNITS: u16 = 179; pub const T_DURATION_UNITS: u16 = 181;
    pub const T_OUTLINE_LEVEL: u16 = 249; pub const T_MANUAL_START: u16 = 387; pub const T_CALENDAR: u16 = 401;
    pub const T_DEADLINE: u16 = 437; pub const T_START_SLACK: u16 = 438; pub const T_FINISH_SLACK: u16 = 439;
    pub const T_GUID: u16 = 1143; pub const T_SEQUENCE: u16 = 1145; pub const T_PARENT_GUID: u16 = 1151;
    pub const T_MANUAL_DURATION: u16 = 1288; pub const T_MANUAL_DURATION_UNITS: u16 = 1289;
    // Resource fields (prefix 0x0C40)
    pub const R_ID: u16 = 0; pub const R_NAME: u16 = 1; pub const R_INITIALS: u16 = 2; pub const R_GROUP: u16 = 3;
    pub const R_MAX_UNITS: u16 = 4; pub const R_RATE: u16 = 6; pub const R_ACTUAL_COST: u16 = 11; pub const R_COST: u16 = 12;
    pub const R_WORK: u16 = 13; pub const R_ACTUAL_WORK: u16 = 14; pub const R_COST_PER_USE: u16 = 18;
    pub const R_REMAINING_COST: u16 = 21; pub const R_REMAINING_WORK: u16 = 22; pub const R_PEAK: u16 = 26; pub const R_UID: u16 = 27;
    pub const R_REGULAR_WORK: u16 = 38; pub const R_GUID: u16 = 728; pub const R_CALENDAR_GUID: u16 = 729; pub const R_SEQUENCE: u16 = 730;
    // Assignment fields (prefix 0x0F40)
    pub const A_UID: u16 = 0; pub const A_TASK: u16 = 1; pub const A_RES: u16 = 2; pub const A_UNITS: u16 = 7;
    pub const A_WORK: u16 = 8; pub const A_ACTUAL_WORK: u16 = 10; pub const A_REGULAR_WORK: u16 = 11; pub const A_REMAINING_WORK: u16 = 12;
    pub const A_START: u16 = 20; pub const A_FINISH: u16 = 21; pub const A_ACTUAL_START: u16 = 22; pub const A_ACTUAL_FINISH: u16 = 23;
    pub const A_DELAY: u16 = 25; pub const A_COST: u16 = 26; pub const A_ACTUAL_COST: u16 = 28; pub const A_REMAINING_COST: u16 = 29;
    pub const A_PERCENT_WORK: u16 = 43; pub const A_TIMEPHASED_REMAINING: u16 = 49; pub const A_TIMEPHASED_ACTUAL: u16 = 50;
    pub const A_CREATED: u16 = 634; pub const A_GUID: u16 = 636; pub const A_TASK_GUID: u16 = 637; pub const A_RES_GUID: u16 = 638;
    // Calendar var keys & Project Props keys
    pub const C_NAME: u16 = 1; pub const C_DATA: u16 = 8; pub const C_DATA_9: u16 = 3;
    pub const P_COMPANY: u32 = 37748736; pub const P_MANAGER: u32 = 37748737; pub const P_START: u32 = 37748738;
    pub const P_FINISH: u32 = 37748739; pub const P_TITLE: u32 = 37748744; pub const P_AUTHOR: u32 = 37748748;
    pub const P_CALENDAR_NAME: u32 = 37748750; pub const P_CURRENCY_SYMBOL: u32 = 37748752;
    pub const P_MINUTES_PER_DAY: u32 = 37748765; pub const P_MINUTES_PER_WEEK: u32 = 37748766;
    pub const P_GUID: u32 = 37748777; pub const P_STATUS_DATE: u32 = 37748805;
    pub const P_DEFAULT_WEEK: u32 = 37753736; pub const P_DAYS_PER_MONTH: u32 = 37753743;
    pub const P_CURRENCY_CODE: u32 = 37753787; pub const P14_PATH: u32 = 893386760;
}
use fid::*;

#[derive(Default, Debug)]
pub(crate) struct FieldMap {
    pub fixed: HashMap<u16, Vec<(u8, usize)>>,
    pub var: HashMap<u16, u16>,
}

impl FieldMap {
    pub fn parse(b: &[u8], prefix: u32) -> Self {
        let (mut fm, mut block, mut last, mut i) = (Self::default(), 0u8, 0usize, 0);
        while i + 28 <= b.len() {
            let (off, vk, ft, cat) = (u16_at(b, i + 4).unwrap_or(0xFFFF), b[i + 6] as u16, u32_at(b, i + 12).unwrap_or(0), u16_at(b, i + 20).unwrap_or(0));
            if cat != 0x0B && cat != 0x64 {
                if off != 0xFFFF {
                    if (off as usize) < last { block = block.saturating_add(1); }
                    last = off as usize;
                }
                if ft >> 16 == prefix {
                    let id = (ft & 0xFFFF) as u16;
                    if off != 0xFFFF {
                        let v = fm.fixed.entry(id).or_default();
                        let at = (block, off as usize);
                        if !v.contains(&at) { v.push(at); }
                    } else if vk != 0 {
                        fm.var.entry(id).or_insert(vk);
                    }
                }
            }
            i += 28;
        }
        fm
    }
    pub fn has(&self, id: u16) -> bool { self.fixed.contains_key(&id) }
    pub fn off0(&self, id: u16) -> Option<usize> { self.fixed.get(&id)?.first().and_then(|&(b, o)| (b == 0).then_some(o)) }
}

pub(crate) fn u16_at(b: &[u8], o: usize) -> Option<u16> { b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])) }
pub(crate) fn i32_at(b: &[u8], o: usize) -> Option<i32> { b.get(o..o + 4).map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]])) }
pub(crate) fn u32_at(b: &[u8], o: usize) -> Option<u32> { i32_at(b, o).map(|v| v as u32) }
pub(crate) fn f64_at(b: &[u8], o: usize) -> Option<f64> { b.get(o..o + 8).map(|s| f64::from_le_bytes(s.try_into().unwrap())) }
pub(crate) fn epoch() -> NaiveDateTime { NaiveDate::from_ymd_opt(1983, 12, 31).unwrap().and_hms_opt(0, 0, 0).unwrap() }
pub(crate) fn tenths_to_min(t: i64) -> i64 { (t as f64 / 10.0).round() as i64 }
pub(crate) fn min_to_tenths(m: i64) -> i64 { m * 10 }
pub(crate) fn is_elapsed_unit(u: u16) -> bool { matches!(u & 0x1F, 4 | 6 | 8 | 10 | 12) }
pub(crate) fn copy_budget(len: usize) -> usize { len.saturating_mul(2).saturating_add(1 << 20) }
pub(crate) fn next_offset(sorted: &[usize], o: usize, len: usize) -> usize { sorted.get(sorted.partition_point(|&x| x <= o)).copied().unwrap_or(len).min(len) }
pub(crate) fn work_res_bit(app: u32) -> (usize, u8) { if app >= 15 { (12, 0x10) } else { (9, 0x02) } }
pub(crate) fn cal_triple(app: u32, a: i32, b: i32, c: i32) -> (i32, i32, i32) { if app >= 15 { (c, a, b) } else { (a, b, c) } }

pub(crate) fn link_layout_votes<'a>(recs: impl Iterator<Item = &'a [u8]>) -> (usize, usize) {
    let is_unit = |u: u16| (3..=12).contains(&u) || u == 19 || u == 20;
    let (mut old, mut new) = (0, 0);
    for r in recs.filter(|r| r.len() >= 20) {
        let (a, b) = (u16_at(r, 14).unwrap_or(0), u16_at(r, 18).unwrap_or(0));
        if is_unit(a) && (b == 0 || b == 0xFFFF) { old += 1; }
        if is_unit(b) { new += 1; }
    }
    (old, new)
}

fn timestamp_at(b: &[u8], o: usize) -> Option<NaiveDateTime> {
    let (t, d) = (u16_at(b, o)?, u16_at(b, o + 2)?);
    if d < 100 || d == 0xFFFF { return None; }
    Some(epoch() + Duration::days(d as i64) + Duration::seconds(if t == 0xFFFF { 0 } else { t } as i64 * 6))
}

fn elapsed_to_working(min: i64, mpw: i64) -> i64 { (min as f64 * mpw as f64 / (7.0 * 1440.0)).round() as i64 }

pub(crate) fn application_version(compobj: &[u8]) -> Option<u32> {
    let n = usize::try_from(i32_at(compobj, 28)?).ok()?;
    let s = std::str::from_utf8(compobj.get(32..32usize.checked_add(n)?)?).ok()?;
    s[s.find("Project")? + 7..].trim_start_matches([' ', '.']).split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

pub(crate) fn utf16_string(b: &[u8]) -> String {
    let v: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&v)
}

pub(crate) fn parse_props(b: &[u8]) -> HashMap<u32, Vec<u8>> {
    let mut m = HashMap::new();
    if b.len() < 16 { return m; }
    let (count, mut i) = (u16_at(b, 12).unwrap_or(0) as usize, 16);
    while m.len() < count && i + 12 <= b.len() {
        let (size, key) = (i32_at(b, i).unwrap_or(0), u32_at(b, i + 4).unwrap_or(0));
        i += 12;
        if size < 1 || i + size as usize > b.len() { break; }
        m.insert(key, b[i..i + size as usize].to_vec());
        i += size as usize + (size as usize % 2);
    }
    m
}

pub(crate) fn summary_actuals(p: &Project) -> Vec<(Option<NaiveDateTime>, Option<NaiveDateTime>)> {
    let (n, parents) = (p.tasks.len(), p.parents());
    let mut actual: Vec<_> = p.tasks.iter().map(|t| (t.actual_start, t.actual_finish)).collect();
    let mut kids = vec![vec![]; n];
    for i in 0..n { if let Some(pi) = parents[i] { kids[pi].push(i); } }
    for i in (0..n).rev() {
        if p.tasks[i].summary && !kids[i].is_empty() {
            let s = kids[i].iter().filter_map(|&k| actual[k].0).min().map(|a| a.min(p.tasks[i].start));
            let f = kids[i].iter().all(|&k| actual[k].1.is_some()).then(|| kids[i].iter().filter_map(|&k| actual[k].1).max()).flatten();
            actual[i] = (s, f);
        }
    }
    actual
}

pub(crate) struct MppFile {
    pub cf: cfb::CompoundFile<Cursor<Vec<u8>>>,
    pub dir: String,
}

impl MppFile {
    pub fn open_114(bytes: Vec<u8>, not_2010: &str) -> Result<Self, String> {
        let cf = open_for_writing(bytes).map_err(|e| format!("The template isn't a readable .mpp file ({e})."))?;
        let dir = cf.read_root_storage().find(|e| e.is_storage() && e.name().trim() == "114")
            .map(|e| e.name().to_string()).ok_or_else(|| not_2010.to_string())?;
        Ok(Self { cf, dir })
    }
    pub fn path(&self, s: &str) -> String { format!("/{}/{s}", self.dir) }
    pub fn read(&mut self, s: &str) -> Option<Vec<u8>> { self.read_root(&self.path(s)) }
    pub fn read_req(&mut self, s: &str) -> Result<Vec<u8>, String> {
        let p = self.path(s);
        let mut st = self.cf.open_stream(&p).map_err(|e| format!("Couldn't read part of the .mpp file ({p}): {e}"))?;
        let mut v = vec![];
        st.read_to_end(&mut v).map_err(|e| e.to_string())?;
        Ok(v)
    }
    pub fn read_root(&mut self, path: &str) -> Option<Vec<u8>> {
        let mut v = vec![];
        self.cf.open_stream(path).ok()?.read_to_end(&mut v).ok()?;
        Some(v)
    }
    pub fn write(&mut self, s: &str, data: &[u8]) -> Result<(), String> { self.write_root(&self.path(s), data) }
    pub fn write_root(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        self.cf.create_stream(path).and_then(|mut s| s.write_all(data)).map_err(|e| format!("Couldn't write the .mpp file: {e}"))
    }
    pub fn into_bytes(mut self) -> Result<Vec<u8>, String> {
        self.cf.flush().map_err(|e| format!("Couldn't write the .mpp file: {e}"))?;
        Ok(self.cf.into_inner().into_inner())
    }
}

pub(crate) fn open_for_writing(bytes: Vec<u8>) -> std::io::Result<cfb::CompoundFile<Cursor<Vec<u8>>>> {
    if cfb::CompoundFile::open_strict(Cursor::new(&bytes[..])).is_ok() {
        return cfb::CompoundFile::open_strict(Cursor::new(bytes));
    }
    let mut src = cfb::CompoundFile::open(Cursor::new(bytes))?;
    let mut out = cfb::CompoundFile::create_with_version(src.version(), Cursor::new(Vec::new()))?;
    let entries: Vec<_> = src.walk().map(|e| (e.path().to_path_buf(), e.is_storage(), *e.clsid(), e.state_bits())).collect();
    for (path, storage, clsid, bits) in entries {
        if path.parent().is_some() {
            if storage { out.create_storage(&path)?; } else {
                let mut data = vec![];
                src.open_stream(&path)?.read_to_end(&mut data)?;
                out.create_stream(&path)?.write_all(&data)?;
            }
        }
        if storage { out.set_storage_clsid(&path, clsid)?; }
        out.set_state_bits(&path, bits)?;
    }
    out.flush()?;
    cfb::CompoundFile::open_strict(Cursor::new(out.into_inner().into_inner()))
}

struct VarData { map: HashMap<i32, HashMap<u16, Vec<u8>>>, wide: bool }

fn parse_var(meta: &[u8], data: &[u8]) -> VarData {
    let mut vd = VarData { map: HashMap::new(), wide: true };
    if meta.len() < 24 || u32_at(meta, 0) != Some(0xFADFADBA) { return vd; }
    let n = u32_at(meta, 8).unwrap_or(0) as usize;
    if n == 0 { return vd; }
    let es = if (meta.len() - 24) / n >= 12 { 12 } else { 8 };
    vd.wide = es == 12;
    let mut budget = copy_budget(data.len());
    for k in 0..n {
        let e = 24 + k * es;
        if e + es > meta.len() { break; }
        let (uid, off, typ) = if es == 12 {
            (i32_at(meta, e).unwrap(), u32_at(meta, e + 4).unwrap() as usize, u16_at(meta, e + 8).unwrap())
        } else {
            let raw = u32_at(meta, e).unwrap();
            ((raw & 0x00FF_FFFF) as i32, u32_at(meta, e + 4).unwrap() as usize, (raw >> 24) as u16)
        };
        let Some(size) = i32_at(data, off) else { continue };
        if size < 0 || off.saturating_add(4 + size as usize) > data.len() || size as usize > budget { continue; }
        budget -= size as usize;
        vd.map.entry(uid).or_default().insert(typ, data[off + 4..off + 4 + size as usize].to_vec());
    }
    vd
}

pub(crate) fn fixed_items(meta: &[u8], data: &[u8]) -> Vec<(Vec<u8>, (usize, usize))> {
    let Some((isz, offs)) = fixed_layout(meta, data) else { return vec![] };
    let mut sorted = offs.clone();
    sorted.sort();
    sorted.dedup();
    let (mut out, mut budget) = (vec![], copy_budget(data.len()));
    for (k, &o) in offs.iter().enumerate() {
        if o >= data.len() { continue; }
        let next = next_offset(&sorted, o, data.len());
        if next - o > budget { continue; }
        budget -= next - o;
        out.push((meta.get(16 + k * isz..16 + (k + 1) * isz).unwrap_or(&[]).to_vec(), (o, next)));
    }
    out
}

pub(crate) fn fixed_ranges(meta: &[u8], data: &[u8]) -> Vec<(usize, usize)> { fixed_items(meta, data).into_iter().map(|(_, r)| r).collect() }

pub(crate) fn fixed_layout(meta: &[u8], data: &[u8]) -> Option<(usize, Vec<usize>)> {
    if meta.len() < 16 || u32_at(meta, 0) != Some(0xFADFADBA) { return None; }
    let (declared, body) = (u32_at(meta, 8).unwrap_or(0) as usize, meta.len() - 16);
    let offsets = |isz: usize| -> Vec<usize> { (0..body / isz).map(|k| u32_at(meta, 16 + k * isz + 4).unwrap_or(0) as usize).collect() };
    let plausible = |offs: &[usize]| -> bool {
        !offs.is_empty() && offs.iter().all(|&o| o <= data.len())
            && offs.windows(2).filter(|w| w[1] >= w[0]).count() * 10 >= offs.len().saturating_sub(1) * 6
    };
    if declared > 0 && body % declared == 0 && body / declared >= 8 {
        let offs = offsets(body / declared);
        if plausible(&offs) { return Some((body / declared, offs)); }
    }
    (8..=128usize).filter(|&isz| body % isz == 0)
        .filter_map(|isz| { let offs = offsets(isz); plausible(&offs).then(|| (offs.len().abs_diff(declared), isz, offs)) })
        .min_by_key(|x| x.0).map(|(_, isz, offs)| (isz, offs))
}

fn meta2_by_offset(meta: &[u8], data: &[u8], m2: &[u8]) -> HashMap<usize, Vec<u8>> {
    let mut out = HashMap::new();
    if let Some((_, offs)) = fixed_layout(meta, data) {
        let n = offs.len();
        if m2.len() > 16 && n > 0 && (m2.len() - 16) % n == 0 {
            let isz2 = (m2.len() - 16) / n;
            for (k, &o) in offs.iter().enumerate() { out.entry(o).or_insert_with(|| m2[16 + k * isz2..16 + (k + 1) * isz2].to_vec()); }
        }
    }
    out
}

#[cfg(test)]
pub fn read_mpp(path: &std::path::Path) -> Result<Project, String> {
    let bytes = crate::storage::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Project".into());
    read_mpp_bytes(bytes, &stem)
}

pub fn read_mpp_bytes(bytes: Vec<u8>, stem: &str) -> Result<Project, String> {
    let cf = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|e| format!("This file is not a readable .mpp file ({e})."))?;
    let names: Vec<(String, bool)> = cf.read_root_storage().map(|e| (e.name().to_string(), e.is_storage())).collect();
    let Some(dir) = names.iter().filter(|(n, s)| *s && matches!(n.trim(), "114" | "112" | "19")).map(|(n, _)| n.clone()).last() else {
        return Err(if names.iter().any(|(n, _)| n.trim() == "18") {
            "This .mpp file was saved by Project 98, which is too old to be read. Save it in a newer format first.".into()
        } else { "This file doesn't look like a project file (no project data found inside).".into() });
    };
    let mut f = MppFile { cf, dir };
    let trim = f.dir.trim().to_string();
    let version = match trim.as_str() { "114" => "MPP (Project 2010 or later)", "112" => "MPP (Project 2007)", _ => "MPP (Project 2000-2003)" };
    let props = f.read("Props").map(|b| parse_props(&b)).unwrap_or_default();
    let app = f.read_root("/\u{1}CompObj").and_then(|b| application_version(&b)).unwrap_or(match trim.as_str() { "19" => 9, "112" => 12, _ => 14 });
    let assn_fm = FIELD_MAP_ASSN.iter().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, 0x0F40));
    let task_fm = FIELD_MAP_TASK.iter().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, 0x0B40)).unwrap_or_default();
    let res_fm = FIELD_MAP_RES.iter().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, 0x0C40)).unwrap_or_default();
    let mpd = props.get(&P_MINUTES_PER_DAY).and_then(|b| i32_at(b, 0)).map(|m| m as i64).filter(|m| (60..=1440).contains(m)).unwrap_or(DAY_MIN);
    let mpw = props.get(&P_MINUTES_PER_WEEK).and_then(|b| i32_at(b, 0)).map(|m| m as i64).filter(|m| (60..=10080).contains(m)).unwrap_or(mpd * 5);
    let is_old = trim == "19";
    let fixed_off = |id: u16, d9: usize, d14: usize| task_fm.off0(id).unwrap_or(if is_old { d9 } else { d14 });
    let (off_uid, off_id, off_dur, off_start, off_finish, off_pct, off_outline) = (
        fixed_off(T_UID, 0, 0), fixed_off(T_ID, 4, 4), fixed_off(T_DURATION, 60, 42), fixed_off(T_START, 88, 64),
        fixed_off(T_FINISH, 92, 68), fixed_off(T_PERCENT, 122, 90), fixed_off(T_OUTLINE_LEVEL, 40, 40),
    );
    let tvar = parse_var(&f.read("TBkndTask/VarMeta").unwrap_or_default(), &f.read("TBkndTask/Var2Data").unwrap_or_default());
    let name_key = pick_text_key(&tvar, if tvar.wide { T_NAME } else { task_fm.var.get(&T_NAME).copied().unwrap_or(11) });
    let (tmeta_raw, tdata_raw) = (f.read("TBkndTask/FixedMeta").unwrap_or_default(), f.read("TBkndTask/FixedData").unwrap_or_default());
    let tmeta2 = meta2_by_offset(&tmeta_raw, &tdata_raw, &f.read("TBkndTask/Fixed2Meta").unwrap_or_default());
    let manual_bit = match app { 14 => Some((8, 0x08)), 15.. => Some((8, 0x80)), _ => None };
    let need = [off_uid, off_id, off_dur, off_start, off_finish, off_outline].into_iter().max().unwrap() + 4;
    let ts = |rec: &[u8], id: u16| task_fm.off0(id).and_then(|o| timestamp_at(rec, o));
    let tu16 = |rec: &[u8], id: u16| task_fm.off0(id).and_then(|o| u16_at(rec, o));

    let (mut raws, mut project_title, mut saw_summary) = (BTreeMap::<u32, (i32, Task, Option<NaiveDateTime>, u32)>::new(), String::new(), false);
    for (meta, (a, b)) in fixed_items(&tmeta_raw, &tdata_raw) {
        let rec = &tdata_raw[a..b];
        if rec.len() < need || u32_at(&meta, 0).is_some_and(|m| m & 2 != 0) { continue; }
        let uid = i32_at(rec, off_uid).unwrap_or(-1);
        if !(0..10_000_000).contains(&uid) { continue; }
        let name = tvar.map.get(&uid).and_then(|m| m.get(&name_key)).map(|b| utf16_string(b)).unwrap_or_default();
        if uid == 0 { project_title = name; saw_summary = true; continue; }
        let manual = manual_bit.zip(tmeta2.get(&a)).is_some_and(|((i, mask), m2)| m2.get(i).is_some_and(|b| b & mask != 0));
        let (mut start, mut finish) = (timestamp_at(rec, off_start), timestamp_at(rec, off_finish));
        if manual && trim == "114" {
            if let Some(s) = ts(rec, T_MANUAL_START) { start = Some(s); finish = ts(rec, T_EARLY_FINISH).or(finish); }
        }
        if start.is_none() && name.trim().is_empty() { continue; }
        let dur_t = i32_at(rec, off_dur).unwrap_or(0).max(0) as i64;
        let dur = if tu16(rec, T_DURATION_UNITS).is_some_and(is_elapsed_unit) { elapsed_to_working(tenths_to_min(dur_t), mpw) } else { tenths_to_min(dur_t) };
        let pct = u16_at(rec, off_pct).unwrap_or(0).min(100) as u8;
        let mut t = Task::new(uid as u32, if name.trim().is_empty() { "(unnamed task)" } else { &name }, dur);
        t.level = (u16_at(rec, off_outline).unwrap_or(1) as u32).clamp(1, 60);
        t.percent = pct;
        t.milestone = dur == 0;
        let mut ctype = ConstraintType::from_ms(tu16(rec, T_CONSTRAINT_TYPE).filter(|c| *c <= 7).unwrap_or(0) as i64);
        let cdate = ctype.needs_date().then(|| ts(rec, T_CONSTRAINT_DATE)).flatten();
        if ctype.needs_date() && cdate.is_none() { ctype = ConstraintType::Asap; }
        (t.constraint_type, t.constraint) = (ctype, cdate);
        if let Some(v) = tu16(rec, T_PRIORITY).filter(|v| *v <= 1000) { t.priority = v as u32; }
        if let Some(v) = tu16(rec, T_TYPE).filter(|v| *v <= 2) { t.task_type = TaskType::from_ms(v as i64); }
        if app <= 14 && meta.len() > 11 { (t.effort_driven, t.ignore_resource_calendar) = (meta[11] & 0x10 != 0, meta[10] & 0x02 != 0); }
        t.calendar = task_fm.off0(T_CALENDAR).and_then(|o| i32_at(rec, o)).filter(|c| *c > 0).map(|c| c as u32);
        t.deadline = ts(rec, T_DEADLINE);
        if manual { (t.mode, t.manual_start) = (TaskMode::Manual, start); }
        t.actual_start = ts(rec, T_ACTUAL_START).or(if pct > 0 { start } else { None });
        t.actual_finish = ts(rec, T_ACTUAL_FINISH).or(if pct >= 100 { finish } else { None });
        let cflags = (1..=20).filter(|&n| flag_bit(trim == "114", app, n).is_some_and(|(o, bit)| u32_at(&meta, o).is_some_and(|w| w & bit != 0))).fold(0u32, |a, n| a | 1 << (n - 1));
        raws.insert(uid as u32, (i32_at(rec, off_id).unwrap_or(uid), t, start, cflags));
    }
    if raws.is_empty() && !saw_summary {
        return Err("No tasks could be read from this .mpp file. It may be password protected or use an unsupported layout.".into());
    }
    let mut list: Vec<_> = raws.into_values().collect();
    list.sort_by_key(|r| (r.0, r.1.uid));
    let min_start = list.iter().filter_map(|r| r.2).min().map(|d| d.date());
    let start = match (props.get(&P_START).and_then(|b| timestamp_at(b, 0)).map(|d| d.date()), min_start) {
        (Some(a), Some(b)) => a.min(b),
        (a, b) => a.or(b).unwrap_or_else(|| chrono::Local::now().date_naive()),
    };
    let mut proj = Project::new_blank(start);
    (proj.start, proj.source, proj.minutes_per_day, proj.minutes_per_week) = (start, version.into(), mpd, mpw);
    proj.name = if project_title.is_empty() { stem.to_string() } else { project_title };
    proj.days_per_month = props.get(&P_DAYS_PER_MONTH).and_then(|b| u16_at(b, 0)).map(|d| d as i64).filter(|d| (1..=31).contains(d)).unwrap_or(20);
    let (calendars, cal_owner) = read_calendars(&mut f, &props, app);
    if !calendars.is_empty() {
        let wanted = props.get(&P_CALENDAR_NAME).map(|b| utf16_string(b).trim().to_string()).filter(|s| !s.is_empty());
        let bases: Vec<&WorkCalendar> = calendars.iter().filter(|c| c.is_base()).collect();
        if let Some(uid) = wanted.and_then(|w| bases.iter().find(|c| c.name.eq_ignore_ascii_case(&w)))
            .or_else(|| bases.iter().find(|c| c.name == "Standard")).or_else(|| bases.first()).map(|c| c.uid)
        {
            (proj.calendar_uid, proj.calendars) = (uid, calendars);
        }
    }
    let cal_uids: HashSet<u32> = proj.calendars.iter().map(|c| c.uid).collect();
    if let Some(c) = props.get(&P_CURRENCY_SYMBOL).map(|b| utf16_string(b).trim().to_string()).filter(|c| !c.is_empty() && c.chars().count() <= 5) { proj.currency = c; }
    proj.status_date = props.get(&P_STATUS_DATE).and_then(|b| timestamp_at(b, 0)).map(|d| d.date());
    proj.manager = props.get(&P_MANAGER).map(|b| utf16_string(b)).unwrap_or_default();
    let (mut file_starts, mut flags) = (HashMap::new(), HashMap::new());
    for (_, mut t, st, cf) in list {
        t.calendar = t.calendar.filter(|c| cal_uids.contains(c));
        if let Some(s) = st { file_starts.insert(t.uid, s); }
        flags.insert(t.uid, cf);
        proj.tasks.push(t);
    }
    proj.normalize_levels();

    // Notes
    if let Some(nk) = if tvar.wide { Some(T_NOTES) } else { task_fm.var.get(&T_NOTES).copied() } {
        for t in &mut proj.tasks {
            if let Some(b) = tvar.map.get(&(t.uid as i32)).and_then(|m| m.get(&nk)).filter(|b| b.starts_with(b"{\\rtf")) { t.notes = rtf_to_text(b); }
        }
    }

    // Custom task fields
    let aliases = if tvar.wide {
        f.read("TBkndTask/Props").map(|b| parse_props(&b)).and_then(|p| p.get(&0x0440_0001).map(|d| parse_custom_aliases(d))).unwrap_or_default()
    } else { vec![] };
    let mut ids: Vec<u16> = aliases.iter().map(|(id, _)| *id).collect();
    for id in custom_field_ids() { if !ids.contains(&id) { ids.push(id); } }
    for id in ids {
        let label = task_field_name(id).unwrap_or_else(|| format!("Field {id}"));
        let alias = aliases.iter().find(|(a, _)| *a == id).map(|(_, n)| n.clone());
        let kind = CustomKind::of_field(&label);
        let values: Vec<Option<String>> = if kind == Some(CustomKind::Flag) {
            let n = label.trim_start_matches("Flag").parse::<u32>().unwrap_or(0);
            proj.tasks.iter().map(|t| Some(if flags.get(&t.uid).is_some_and(|f| f & (1 << (n - 1)) != 0) { FLAG_YES.into() } else { String::new() })).collect()
        } else {
            let Some(key) = (if tvar.wide { Some(id) } else { task_fm.var.get(&id).copied() }) else { continue };
            let raw: Vec<_> = proj.tasks.iter().map(|t| tvar.map.get(&(t.uid as i32)).and_then(|m| m.get(&key))).collect();
            let kind = kind.unwrap_or(if raw.iter().flatten().all(|b| b.len() == 8 && looks_like_number(b)) { CustomKind::Number } else { CustomKind::Text });
            raw.into_iter().map(|b| b.map(|b| custom_from_mpp(kind, b, mpd))).collect()
        };
        let shown = if alias.is_some() { values.iter().any(Option::is_some) } else { values.iter().flatten().any(|v| !is_blank_custom(v)) };
        if !shown { continue; }
        let numeric = values.iter().flatten().all(|v| v.is_empty() || v.parse::<f64>().is_ok()) && !matches!(kind, Some(CustomKind::Text | CustomKind::Date | CustomKind::Duration | CustomKind::Flag));
        let k = proj.custom_fields.len();
        proj.custom_fields.push(CustomField { name: alias.unwrap_or_else(|| label.clone()), field: label, field_id: 0x0B40_0000 + id as u32, numeric });
        for (row, v) in values.into_iter().enumerate() { proj.set_custom_value(row, k, v.unwrap_or_default()); }
    }

    // Links
    let task_uids = proj.rows_by_uid();
    let (cmeta, cdata) = (f.read("TBkndCons/FixedMeta").unwrap_or_default(), f.read("TBkndCons/FixedData").unwrap_or_default());
    let cons: Vec<&[u8]> = fixed_ranges(&cmeta, &cdata).into_iter().map(|(a, b)| &cdata[a..b]).collect();
    let (old_v, new_v) = link_layout_votes(cons.iter().copied());
    let (lag_at, units_at) = if new_v > old_v { (14, 18) } else { (16, 14) };
    let mut seen_links = HashSet::new();
    for rec in cons {
        if rec.len() < 20 { continue; }
        let (pred, succ, kind, raw, units) = (
            i32_at(rec, 4).unwrap_or(-1), i32_at(rec, 8).unwrap_or(-1), u16_at(rec, 12).unwrap_or(1),
            i32_at(rec, lag_at).unwrap_or(0) as i64, u16_at(rec, units_at).unwrap_or(0) & 0x1F,
        );
        if pred < 1 || succ < 1 || kind > 3 || pred == succ { continue; }
        let (pred, succ) = (pred as u32, succ as u32);
        let (Some(&pi), Some(&si)) = (task_uids.get(&pred), task_uids.get(&succ)) else { continue };
        if !seen_links.insert((pred, succ)) { continue; }
        let lag = match units {
            19 | 20 => (proj.tasks[pi].duration as f64 * raw as f64 / 1000.0).round() as i64,
            u if is_elapsed_unit(u) => elapsed_to_working(tenths_to_min(raw), mpw),
            _ => tenths_to_min(raw),
        };
        proj.tasks[si].preds.push(Link { pred, kind: LinkType::from_ms(kind as i64), lag });
    }
    proj.drop_direct_cycles();

    // Resources
    let rvar = parse_var(&f.read("TBkndRsc/VarMeta").unwrap_or_default(), &f.read("TBkndRsc/Var2Data").unwrap_or_default());
    let rkey = |id: u16, dflt: u16| if rvar.wide { id } else { res_fm.var.get(&id).copied().unwrap_or(dflt) };
    let (rk_name, rk_init, rk_grp) = (rkey(R_NAME, 1), rkey(R_INITIALS, 2), rkey(R_GROUP, 3));
    let (rmeta_raw, rdata_raw) = (f.read("TBkndRsc/FixedMeta").unwrap_or_default(), f.read("TBkndRsc/FixedData").unwrap_or_default());
    let rmeta2 = meta2_by_offset(&rmeta_raw, &rdata_raw, &f.read("TBkndRsc/Fixed2Meta").unwrap_or_default());
    let off_res_uid = res_fm.off0(R_UID).unwrap_or(if app >= 15 { 4 } else { 0 });
    let mut res_recs: BTreeMap<i32, (Vec<u8>, &[u8], Option<u8>)> = BTreeMap::new();
    for (meta, (a, b)) in fixed_items(&rmeta_raw, &rdata_raw) {
        if let Some(u) = i32_at(&rdata_raw[a..b], off_res_uid).filter(|u| *u > 0) {
            res_recs.entry(u).or_insert((meta, &rdata_raw[a..b], rmeta2.get(&a).and_then(|m| m.get(8)).copied()));
        }
    }
    let mut res_uids_in: Vec<i32> = if res_recs.is_empty() { rvar.map.keys().copied().filter(|u| *u > 0).collect() } else { res_recs.keys().copied().collect() };
    res_uids_in.sort();
    res_uids_in.dedup();
    let (w_off, w_mask) = work_res_bit(app);
    for uid in res_uids_in {
        let Some(m) = rvar.map.get(&uid) else { continue };
        let name = m.get(&rk_name).map(|b| utf16_string(b)).unwrap_or_default();
        if name.trim().is_empty() { continue; }
        let mut r = Resource::new(uid as u32, &name);
        if let Some(i) = m.get(&rk_init).map(|b| utf16_string(b)).filter(|i| !i.is_empty() && i.chars().count() <= 10) { r.initials = i; }
        if let Some(g) = m.get(&rk_grp).map(|b| utf16_string(b)).filter(|g| g.chars().count() <= 60) { r.group = g; }
        if let Some((meta, rec, meta2)) = res_recs.get(&uid) {
            let rf = |id: u16| res_fm.off0(id).and_then(|o| f64_at(rec, o)).filter(|v| v.is_finite() && *v >= 0.0);
            if let Some(v) = rf(R_RATE) { r.rate = v; }
            if let Some(v) = rf(R_MAX_UNITS) { r.max_units = v / 10000.0; }
            if let Some(v) = rf(R_COST_PER_USE) { r.cost_per_use = v / 100.0; }
            if meta.get(w_off).is_some_and(|b| b & w_mask == 0) {
                r.kind = if !is_old && meta2.is_some_and(|b| b & COST_RES_BIT.1 != 0) { ResKind::Cost } else { ResKind::Material };
            }
        }
        r.calendar = cal_owner.get(&(uid as u32)).copied().filter(|c| cal_uids.contains(c));
        proj.resources.push(r);
    }
    let res_uids: HashSet<u32> = proj.resources.iter().map(|r| r.uid).collect();
    let owners: HashMap<u32, String> = proj.resources.iter().filter_map(|r| Some((r.calendar?, r.name.clone()))).collect();
    let task_cals: HashSet<u32> = proj.tasks.iter().filter_map(|t| t.calendar).collect();
    proj.calendars.retain(|c| c.is_base() || owners.contains_key(&c.uid) || task_cals.contains(&c.uid));
    for c in &mut proj.calendars { if c.name.is_empty() { c.name = owners.get(&c.uid).cloned().unwrap_or_else(|| format!("Calendar {}", c.uid)); } }

    // Assignments
    let (ameta, adata) = (f.read("TBkndAssn/FixedMeta").unwrap_or_default(), f.read("TBkndAssn/FixedData").unwrap_or_default());
    let af = |id: u16, dflt: Option<usize>| match assn_fm.as_ref().and_then(|m| m.fixed.get(&id)).and_then(|v| v.first()) {
        Some(&(0, o)) => Some(o), Some(_) => None, None => dflt,
    };
    let (off_at, off_ar, off_u, off_w) = (af(A_TASK, Some(4)).unwrap_or(4), af(A_RES, Some(8)).unwrap_or(8), af(A_UNITS, None), af(A_WORK, None));
    let mut seen_assn = HashSet::new();
    for (meta, (a, b)) in fixed_items(&ameta, &adata) {
        let rec = &adata[a..b];
        if (rec.len() < 100 && assn_fm.is_none()) || meta.first().is_some_and(|b| *b != 0) { continue; }
        let (tu, ru) = (i32_at(rec, off_at).unwrap_or(-1), i32_at(rec, off_ar).unwrap_or(-1));
        if tu < 1 || ru < 1 { continue; }
        let (tu, ru) = (tu as u32, ru as u32);
        let Some(&i) = task_uids.get(&tu) else { continue };
        if !res_uids.contains(&ru) || !seen_assn.insert((tu, ru)) { continue; }
        let units = off_u.and_then(|o| f64_at(rec, o)).filter(|v| v.is_finite() && *v >= 0.0).map_or(1.0, |v| v / 10000.0);
        let work = if proj.res_by_uid(ru).is_some_and(|r| r.kind == ResKind::Material) { 0 } else {
            off_w.and_then(|o| f64_at(rec, o)).filter(|v| v.is_finite() && *v >= 0.0)
                .map_or_else(|| (proj.tasks[i].duration as f64 * units).round() as i64, |v| (v / 1000.0).round() as i64)
        };
        proj.tasks[i].assignments.push(Assignment::new(ru, units, work));
    }

    proj.next_uid = proj.tasks.iter().map(|t| t.uid).max().unwrap_or(0) + 1;
    proj.next_res_uid = proj.resources.iter().map(|r| r.uid).max().unwrap_or(0) + 1;
    proj.schedule();
    for t in &mut proj.tasks { if t.summary { t.milestone = false; } }
    proj.keep_file_starts(&file_starts);
    Ok(proj)
}

pub fn rtf_to_text(b: &[u8]) -> String {
    let src = String::from_utf8_lossy(b);
    if !src.starts_with("{\\rtf") { return src.trim_matches('\0').trim().to_string(); }
    let (turkish, cyrillic) = (src.contains("\\fcharset162"), src.contains("\\ansicpg1251"));
    let byte_char = |v: u8| -> char {
        if turkish {
            if let Some(&(_, c)) = [(0xD0u8, 'Ğ'), (0xDD, 'İ'), (0xDE, 'Ş'), (0xF0, 'ğ'), (0xFD, 'ı'), (0xFE, 'ş')].iter().find(|&&(k, _)| k == v) { return c; }
        }
        match v {
            0x91 | 0x92 => '\'', 0x93 | 0x94 => '"', 0x96 | 0x97 => '-',
            0x80.. if cyrillic => crate::mpx::CP1251.chars().nth((v - 0x80) as usize).unwrap_or('?'),
            0x80..=0x9F => crate::mpx::CP1252.chars().nth((v - 0x80) as usize).unwrap_or('?'),
            _ => v as char,
        }
    };
    let (c, mut out, mut i, mut depth, mut skip_depth, mut skip_chars, mut uc, mut high) = (src.chars().collect::<Vec<_>>(), String::new(), 0, 0i32, None, 0usize, vec![1usize], None::<u32>);
    while i < c.len() {
        match c[i] {
            '{' => {
                depth += 1; uc.push(*uc.last().unwrap_or(&1)); i += 1;
                let rest: String = c[i..c.len().min(i + 12)].iter().collect();
                if skip_depth.is_none() && ["\\*", "\\fonttbl", "\\colortbl", "\\stylesheet", "\\info"].iter().any(|k| rest.starts_with(k)) { skip_depth = Some(depth); }
            }
            '}' => { if skip_depth == Some(depth) { skip_depth = None; } depth -= 1; if uc.len() > 1 { uc.pop(); } i += 1; }
            '\\' => {
                i += 1;
                if i >= c.len() { break; }
                let n = c[i];
                if n == '\'' && i + 2 < c.len() {
                    let hex: String = c[i + 1..i + 3].iter().collect();
                    i += 3;
                    if skip_chars > 0 { skip_chars -= 1; } else if skip_depth.is_none() { if let Ok(v) = u8::from_str_radix(&hex, 16) { out.push(byte_char(v)); } }
                    continue;
                }
                if !n.is_ascii_alphabetic() { if skip_depth.is_none() && matches!(n, '\\' | '{' | '}') { out.push(n); } i += 1; continue; }
                let s = i;
                while i < c.len() && c[i].is_ascii_alphabetic() { i += 1; }
                let word: String = c[s..i].iter().collect();
                let ns = i;
                if i < c.len() && c[i] == '-' { i += 1; }
                while i < c.len() && c[i].is_ascii_digit() { i += 1; }
                let num: Option<i32> = c[ns..i].iter().collect::<String>().parse().ok();
                if i < c.len() && c[i] == ' ' { i += 1; }
                match word.as_str() {
                    "bin" => i = i.saturating_add(num.unwrap_or(0).max(0) as usize).min(c.len()),
                    "uc" => if let (Some(n), Some(last)) = (num, uc.last_mut()) { *last = n.clamp(0, 16) as usize; },
                    _ if skip_depth.is_some() => {}
                    "par" | "line" => out.push('\n'),
                    "tab" => out.push('\t'),
                    "u" => if let Some(v) = num {
                        let v = if v < 0 { v + 65536 } else { v } as u32;
                        match (high.take(), v) {
                            (_, 0xD800..=0xDBFF) => high = Some(v),
                            (Some(h), 0xDC00..=0xDFFF) => out.extend(char::from_u32(0x10000 + ((h - 0xD800) << 10) + (v - 0xDC00))),
                            _ => out.extend(char::from_u32(v)),
                        }
                        skip_chars = *uc.last().unwrap_or(&1);
                    },
                    _ => {}
                }
            }
            '\r' | '\n' | '\0' => i += 1,
            ch => { if skip_chars > 0 { skip_chars -= 1; } else if skip_depth.is_none() && depth >= 1 { out.push(ch); } i += 1; }
        }
    }
    out.trim().to_string()
}

pub(crate) fn text_ends(d: &[u8], end: usize) -> Vec<u32> {
    let end = end.min(d.len());
    let mut out = vec![0u32; end + 2];
    for i in (0..end + 2).rev() { out[i] = if i + 1 >= end || (d[i] == 0 && d[i + 1] == 0) { i as u32 } else { out[i + 2] }; }
    out
}

fn parse_custom_aliases(d: &[u8]) -> Vec<(u16, String)> {
    let mut out = vec![];
    let Some(count) = u32_at(d, 8) else { return out };
    let ends = text_ends(d, d.len());
    for k in 0..(count as usize).min(500) {
        let (Some(ft), Some(off)) = (u32_at(d, 12 + k * 8), u32_at(d, 16 + k * 8)) else { break };
        let start = 4 + off as usize;
        if ft >> 16 != 0x0B40 || start >= d.len() { continue; }
        let end = ends.get(start).map_or(start, |&e| e as usize);
        if end - start > 4 * MAX_FIELD_NAME_CHARS { continue; }
        let name = utf16_string(&d[start..end]);
        if !name.trim().is_empty() && name.chars().count() <= MAX_FIELD_NAME_CHARS { out.push(((ft & 0xFFFF) as u16, name)); }
    }
    out
}

fn looks_like_number(b: &[u8]) -> bool {
    let v = f64::from_le_bytes(b[..8].try_into().unwrap());
    v.is_finite() && (v == 0.0 || (v.abs() >= 1e-9 && v.abs() < 1e15))
}

fn custom_field_ids() -> Vec<u16> {
    const ORDER: [&str; 8] = ["Text", "Number", "Cost", "Date", "Start", "Finish", "Duration", "Flag"];
    let mut ids: Vec<(usize, u32, u16)> = (0..400u16).filter_map(|id| {
        let name = task_field_name(id)?;
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
        Some((ORDER.iter().position(|&o| o == base)?, name[base.len()..].parse().ok()?, id))
    }).collect();
    ids.sort();
    ids.into_iter().map(|(_, _, id)| id).collect()
}

fn custom_from_mpp(kind: CustomKind, b: &[u8], mpd: i64) -> String {
    let num = || f64_at(b, 0).filter(|v| v.is_finite());
    match kind {
        CustomKind::Text => utf16_string(b),
        CustomKind::Number => num().map(fmt_custom_number).unwrap_or_default(),
        CustomKind::Cost => num().map(|v| fmt_custom_number(v / 100.0)).unwrap_or_default(),
        CustomKind::Date => timestamp_at(b, 0).map(fmt_custom_date).unwrap_or_default(),
        CustomKind::Duration => i32_at(b, 0).map(|t| fmt_custom_duration(tenths_to_min(t as i64), mpd)).unwrap_or_default(),
        CustomKind::Flag => String::new(),
    }
}

fn is_blank_custom(v: &str) -> bool { v.is_empty() || v.parse::<f64>().is_ok_and(|n| n == 0.0) || v == "0 days" }

pub(crate) fn flag_bit(mpp14: bool, app: u32, n: u32) -> Option<(usize, u32)> {
    match (mpp14, app, n) {
        (_, _, 0 | 21..) => None,
        (false, _, n) => Some((37, 0x20 << (n - 1))),
        (true, ..=14, n) => Some((35, 0x40 << (n - 1))),
        (true, _, 1..=10) => Some((24, 0x2 << (n - 1))),
        (true, _, n) => Some((33, 0x2 << (n - 11))),
    }
}

fn read_periods(d: &[u8], count: usize, starts: usize, lens: usize) -> Periods {
    let mut p = vec![];
    for k in 0..count.min(5) {
        let (Some(s), Some(l)) = (u16_at(d, starts + 2 * k), u32_at(d, lens + 4 * k)) else { break };
        let (s, e) = (s as u32 / 10, (s as u32 / 10 + l / 10).min(1440));
        if e > s { p.push((s as u16, e as u16)); }
    }
    crate::calendar::normalize(&mut p);
    p
}

fn day_block(d: &[u8], o: usize) -> Option<Option<Periods>> {
    let (flag, n) = (u16_at(d, o)?, u16_at(d, o + 2)? as usize);
    Some(if flag == 1 { None } else { Some(read_periods(d, n, o + 8, o + 20)) })
}

fn exceptions_12(d: &[u8]) -> Vec<CalException> {
    let (mut out, Some(count), mut off) = (vec![], u16_at(d, 420), 424) else { return vec![] };
    for _ in 0..count {
        let (Some(a), Some(b), Some(nlen)) = (u16_at(d, off), u16_at(d, off + 2), u32_at(d, off + 88)) else { break };
        let (occ, n_p) = (u16_at(d, off + 4).unwrap_or(0) as i64, u16_at(d, off + 14).unwrap_or(0) as usize);
        let periods = read_periods(d, n_p, off + 20, off + 32);
        let name = (off + 92).checked_add(nlen as usize).and_then(|e| d.get(off + 92..e)).map(utf16_string).unwrap_or_default();
        off = (nlen as usize).checked_next_multiple_of(4).and_then(|n| (off + 92).checked_add(n)).unwrap_or(usize::MAX).min(d.len());
        if a < 100 || b < a || b == 0xFFFF { continue; }
        let (from, to) = (epoch().date() + Duration::days(a as i64), epoch().date() + Duration::days(b as i64));
        let (span, name) = ((to - from).num_days() + 1, if name.is_empty() { "Exception".into() } else { name });
        if occ == span || (occ == 0 && span <= 31) {
            out.push(CalException { name, from, to, periods });
        } else if from.month() == to.month() && from.day() == to.day() && (to.year() - from.year() + 1) as i64 == occ {
            for y in from.year()..=to.year() {
                if let Some(day) = NaiveDate::from_ymd_opt(y, from.month(), from.day()) {
                    out.push(CalException { name: name.clone(), from: day, to: day, periods: periods.clone() });
                }
            }
        }
    }
    out
}

fn exceptions_9(d: &[u8]) -> Vec<CalException> {
    let Some(count) = u16_at(d, 0) else { return vec![] };
    (0..count as usize).filter_map(|k| {
        let off = 4 + 7 * 60 + k * 64;
        let (a, b) = (u16_at(d, off)?, u16_at(d, off + 2)?);
        (a >= 100 && b >= a && b != 0xFFFF).then(|| CalException {
            name: "Exception".into(),
            from: epoch().date() + Duration::days(a as i64),
            to: epoch().date() + Duration::days(b as i64),
            periods: read_periods(d, u16_at(d, off + 6).unwrap_or(0) as usize, off + 12, off + 24),
        })
    }).collect()
}

fn read_calendars(f: &mut MppFile, props: &HashMap<u32, Vec<u8>>, app: u32) -> (Vec<WorkCalendar>, HashMap<u32, u32>) {
    let old = f.dir.trim() == "19";
    let var = parse_var(&f.read("TBkndCal/VarMeta").unwrap_or_default(), &f.read("TBkndCal/Var2Data").unwrap_or_default());
    let (cm, cd) = (f.read("TBkndCal/FixedMeta").unwrap_or_default(), f.read("TBkndCal/FixedData").unwrap_or_default());
    let mut default_week: [Periods; 7] = std::array::from_fn(|d| if d == 0 || d == 6 { vec![] } else { crate::calendar::standard_day() });
    if let Some(b) = props.get(&P_DEFAULT_WEEK) {
        let base = if b.len() >= 424 { 4 } else { 0 };
        for (d, w) in default_week.iter_mut().enumerate() { if let Some(Some(p)) = day_block(b, base + d * 60) { *w = p; } }
    }
    let (mut cals, mut seen, mut owner) = (vec![], HashSet::new(), HashMap::new());
    for (s0, s1) in fixed_ranges(&cm, &cd) {
        let rec = &cd[s0..s1];
        let (Some(a), Some(b), Some(c)) = (i32_at(rec, 0), i32_at(rec, 4), i32_at(rec, 8)) else { continue };
        let (uid, base, res) = cal_triple(app, a, b, c);
        if uid <= 0 || !seen.insert(uid) { continue; }
        let m = var.map.get(&uid);
        let name = m.and_then(|m| m.get(&C_NAME)).map(|b| utf16_string(b)).unwrap_or_default();
        let data = m.and_then(|m| m.get(if old { &C_DATA_9 } else { &C_DATA }));
        let (derived, wstart) = (base > 0, if old { 4 } else { 0 });
        let week = std::array::from_fn(|d| match data.and_then(|x| day_block(x, wstart + d * 60)).unwrap_or(None) {
            Some(p) => Some(p), None if derived => None, None => Some(default_week[d].clone()),
        });
        let exceptions = data.map_or_else(Vec::new, |x| if old { exceptions_9(x) } else { exceptions_12(x) });
        if derived && res > 0 { owner.insert(res as u32, uid as u32); }
        cals.push(WorkCalendar { uid: uid as u32, name, base: derived.then_some(base as u32), week, exceptions });
    }
    let base_uids: HashSet<u32> = cals.iter().filter(|c| c.is_base()).map(|c| c.uid).collect();
    for c in &mut cals {
        if c.base.is_some_and(|b| !base_uids.contains(&b)) {
            c.base = None;
            for d in 0..7 { if c.week[d].is_none() { c.week[d] = Some(default_week[d].clone()); } }
        }
        if c.name.is_empty() && c.is_base() { c.name = format!("Calendar {}", c.uid); }
    }
    (cals, owner)
}

fn pick_text_key(vd: &VarData, preferred: u16) -> u16 {
    if vd.map.values().any(|m| m.get(&preferred).is_some_and(|b| !utf16_string(b).trim().is_empty())) { return preferred; }
    let mut counts: HashMap<u16, usize> = HashMap::new();
    for (k, b) in vd.map.values().flat_map(|m| m.iter()) {
        let s = utf16_string(b);
        if !s.trim().is_empty() && s.chars().all(|c| !c.is_control()) && s.len() < 400 { *counts.entry(*k).or_default() += 1; }
    }
    counts.into_iter().max_by_key(|&(_, c)| c).map_or(preferred, |(k, _)| k)
}

#[cfg(test)]
pub(crate) fn patch_stream(bytes: Vec<u8>, stream: &str, f: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut mf = MppFile::open_114(bytes, "114").unwrap();
    let mut v = mf.read(stream).unwrap();
    f(&mut v);
    mf.write(stream, &v).unwrap();
    mf.into_bytes().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(bytes: &[u8], s: &str) -> Vec<u8> { MppFile::open_114(bytes.to_vec(), "114").unwrap().read(s).unwrap() }

    fn plan() -> Project {
        let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.tasks = vec![Task::new(1, "First", p.minutes_per_day * 2), Task { preds: vec![Link { pred: 1, kind: LinkType::FS, lag: 0 }], ..Task::new(2, "Second", p.minutes_per_day) }];
        p.next_uid = 3;
        p.schedule();
        p
    }

    fn fixed_meta(count: usize, isz: usize, off: impl Fn(usize) -> u32) -> Vec<u8> {
        let mut m = [0xFADFADBAu32, 0, count as u32, 0].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>();
        for k in 0..count {
            let mut item = vec![0u8; isz];
            item[4..8].copy_from_slice(&off(k).to_le_bytes());
            m.extend(item);
        }
        m
    }

    #[test]
    fn many_var_entries_on_one_value_are_not_copied_over_and_over() {
        let mut data = (1u32 << 20).to_le_bytes().to_vec();
        data.resize(4 + (1 << 20), 7);
        let n = 2000i32;
        let mut meta = [0xFADFADBAu32, 0, n as u32, 0, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>();
        for k in 0..n { meta.extend([k as u32, 0, 14].into_iter().flat_map(u32::to_le_bytes)); }
        let vd = parse_var(&meta, &data);
        let total: usize = vd.map.values().flat_map(|m| m.values()).map(Vec::len).sum();
        assert!(total <= copy_budget(data.len()) && vd.map.contains_key(&0), "{total}");
    }

    #[test]
    fn many_fixed_items_on_one_record_are_not_copied_over_and_over() {
        let (data, meta) = (vec![1u8; 1 << 20], fixed_meta(200_000, 16, |_| 0));
        let ranges = fixed_items(&meta, &data);
        let total: usize = ranges.iter().map(|(_, (a, b))| b - a).sum();
        assert!(!ranges.is_empty() && total <= copy_budget(data.len()));
        assert_eq!(fixed_ranges(&fixed_meta(4, 16, |k| [0, 10, 10, 30][k]), &[0; 40]), [(0, 10), (10, 30), (10, 30), (30, 40)]);
    }

    #[test]
    fn notes_with_characters_beyond_the_basic_plane_read_back() {
        let note = "Done 😀 and 𝄞 ok";
        assert_eq!(rtf_to_text(&crate::mppwrite::text_to_rtf(note)), note);
        for (inp, want) in [
            (&b"{\\rtf1\\uc0 A\\u55357\\u56832 B}"[..], "A😀B"),
            (b"{\\rtf1\\uc2 A\\u233xyB}", "AéB"),
            (b"{\\rtf1 A{\\*\\blip\\bin4 }{\\x}B}", "AB"),
            (b"{\\rtf1 A\\bin3 {{{B}", "AB"),
        ] { assert_eq!(rtf_to_text(inp), want); }
    }

    #[test]
    fn lengths_from_the_file_dont_overflow() {
        let mut co = vec![0u8; 40];
        for v in [-8i32, i32::MAX] { co[28..32].copy_from_slice(&v.to_le_bytes()); assert_eq!(application_version(&co), None); }
        let mut d = vec![0u8; 424 + 92];
        for (at, v) in [(420, 3u16), (424, 200), (426, 200), (428, 1)] { d[at..at + 2].copy_from_slice(&v.to_le_bytes()); }
        d[424 + 88..424 + 92].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(exceptions_12(&d).len(), 1);
    }

    #[test]
    fn text_ends_match_a_scan() {
        let d = [65, 0, 0, 0, 66, 0, 67, 0, 0, 0, 0, 68, 0];
        for (start, &end) in text_ends(&d, d.len()).iter().enumerate() {
            let mut stop = start;
            while stop + 1 < d.len() && !(d[stop] == 0 && d[stop + 1] == 0) { stop += 2; }
            assert_eq!(end as usize, stop, "{start}");
        }
    }

    #[test]
    fn many_custom_field_names_are_read_in_linear_time() {
        let (n, mut d) = (100_000usize, vec![0u8; 12]);
        d[8..12].copy_from_slice(&(n as u32).to_le_bytes());
        let text_at = (12 + n * 8 - 4) as u32;
        for _ in 0..n { d.extend(0x0B40_0000u32.to_le_bytes()); d.extend(text_at.to_le_bytes()); }
        d.extend(std::iter::repeat_n([65u8, 0], 200_000).flatten());
        let t = std::time::Instant::now();
        let _ = parse_custom_aliases(&d);
        assert!(t.elapsed().as_secs() < 5);
    }

    #[test]
    fn names_keep_leading_and_trailing_spaces() {
        let mut p = plan();
        p.tasks[0].name = "  Indented ".into();
        let built = crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p).unwrap();
        assert_eq!(read_mpp_bytes(built, "x").unwrap().tasks[0].name, "  Indented ");
    }

    #[test]
    fn elapsed_durations_and_lags_are_read_as_their_working_share() {
        let p = plan();
        let built = crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p).unwrap();
        let props = parse_props(&stream(&built, "Props"));
        let fm = FIELD_MAP_TASK.iter().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, 0x0B40)).unwrap();
        let at = |id: u16| fm.off0(id).unwrap();
        let meta = stream(&built, "TBkndTask/FixedMeta");
        let file = patch_stream(built, "TBkndTask/FixedData", |data| {
            let (a, _) = fixed_ranges(&meta, data).into_iter().find(|(a, _)| i32_at(data, a + at(T_UID)) == Some(1)).unwrap();
            data[a + at(T_DURATION)..][..4].copy_from_slice(&(2 * 1440 * 10i32).to_le_bytes());
            data[a + at(T_DURATION_UNITS)..][..2].copy_from_slice(&8u16.to_le_bytes());
        });
        let cmeta = stream(&file, "TBkndCons/FixedMeta");
        let with_lag = |u: u16, l: i32| patch_stream(file.clone(), "TBkndCons/FixedData", |data| {
            let (a, _) = fixed_ranges(&cmeta, data)[0];
            data[a + 14..a + 16].copy_from_slice(&u.to_le_bytes());
            data[a + 16..a + 20].copy_from_slice(&l.to_le_bytes());
        });
        let (mpw, src) = (p.minutes_per_week, with_lag(8, 1440 * 10));
        let q = read_mpp_bytes(src.clone(), "x").unwrap();
        assert_eq!(q.tasks[0].duration, (2.0 * 1440.0 * mpw as f64 / 10080.0).round() as i64);
        assert_eq!(q.tasks[1].preds[0].lag, (1440.0 * mpw as f64 / 10080.0).round() as i64);
        assert_eq!(read_mpp_bytes(with_lag(19, 500), "x").unwrap().tasks[1].preds[0].lag, (q.tasks[0].duration as f64 / 2.0).round() as i64);
        let rebuilt = crate::mppbuild::build_mpp(crate::mppbuild::Template::Original(&src, &q), &q).unwrap();
        assert_eq!(read_mpp_bytes(rebuilt, "x").unwrap().tasks[0].duration, q.tasks[0].duration);
        let mut e = q.clone();
        e.tasks[0].duration += 60;
        e.schedule();
        let (saved, _, _) = crate::mppwrite::write_mpp_bytes(src, &q, &e).unwrap();
        assert_eq!(read_mpp_bytes(saved, "x").unwrap().tasks[0].duration, e.tasks[0].duration);
    }
}
