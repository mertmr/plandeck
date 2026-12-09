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
pub(crate) const FIELD_MAP_ASSN: [u32; 2] = [50331671, 131095];

// Field identifiers (low 16 bits of the Project field id).
const F_TASK_UID: u16 = 86;
const F_TASK_ID: u16 = 23;
const F_TASK_NAME: u16 = 14;
const F_TASK_DURATION: u16 = 29;
/// The time unit the duration is shown in (elapsed units mean the duration runs through nights
/// and weekends).
const F_TASK_DURATION_UNITS: u16 = 181;
const F_TASK_START: u16 = 35;
const F_TASK_FINISH: u16 = 36;
const F_TASK_PERCENT: u16 = 32;
const F_TASK_OUTLINE: u16 = 249;
const F_TASK_CONSTRAINT_TYPE: u16 = 17;
const F_TASK_CONSTRAINT_DATE: u16 = 18;
const F_TASK_PRIORITY: u16 = 25;
const F_TASK_ACTUAL_START: u16 = 41;
const F_TASK_ACTUAL_FINISH: u16 = 42;
const F_TASK_TYPE: u16 = 128;
const F_TASK_CALENDAR: u16 = 401;
const F_TASK_DEADLINE: u16 = 437;
const F_TASK_EARLY_FINISH: u16 = 38;
/// In Project 2010 and later files, the start Project shows for a manually scheduled task (the
/// Start field there holds the date the task would have if it were scheduled automatically).
const F_TASK_MANUAL_START_14: u16 = 387;
const F_RES_UID: u16 = 27;
const F_RES_MAX_UNITS: u16 = 4;
const F_RES_RATE: u16 = 6;
const F_RES_COST_PER_USE: u16 = 18;
const F_ASSN_TASK: u16 = 1;
const F_ASSN_RES: u16 = 2;
const F_ASSN_UNITS: u16 = 7;
const F_ASSN_WORK: u16 = 8;
const F_RES_NAME: u16 = 1;
const F_RES_INITIALS: u16 = 2;
const F_RES_GROUP: u16 = 3;

// Project properties ("Props" stream keys).
const PROP_CALENDAR_NAME: u32 = 37748750;
const PROP_CURRENCY_SYMBOL: u32 = 37748752;
const PROP_MINUTES_PER_DAY: u32 = 37748765;
const PROP_MINUTES_PER_WEEK: u32 = 37748766;
const PROP_DAYS_PER_MONTH: u32 = 37753743;
const PROP_PROJECT_START: u32 = 37748738;
/// The default working hours (seven 60-byte day blocks) used by base calendar days left at default.
const PROP_DEFAULT_WEEK: u32 = 37753736;
const PROP_STATUS_DATE: u32 = 37748805;
const PROP_MANAGER: u32 = 37748737;

// Calendar variable data keys (Project 2000-2003 keeps the calendar data under key 3).
const CAL_NAME: u16 = 1;
const CAL_DATA: u16 = 8;
const CAL_DATA_9: u16 = 3;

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

/// Working minutes in a day as set in the file ("Hours per day").
pub(crate) fn minutes_per_day(props: &HashMap<u32, Vec<u8>>) -> i64 {
    props.get(&PROP_MINUTES_PER_DAY).and_then(|b| i32_at(b, 0)).map(|m| m as i64).filter(|m| (60..=1440).contains(m)).unwrap_or(DAY_MIN)
}

/// A stored duration (tenths of a minute) in minutes.
pub(crate) fn tenths_to_min(tenths: i64) -> i64 {
    (tenths as f64 / 10.0).round() as i64
}

/// Whether a stored time unit is an elapsed one (elapsed minutes, hours, days, weeks, months).
pub(crate) fn is_elapsed_unit(u: u16) -> bool {
    matches!(u & 0x1F, 4 | 6 | 8 | 10 | 12)
}

/// The working share of elapsed minutes, which run through nights and weekends (as Project XML
/// files are read).
fn elapsed_to_working(min: i64, mpw: i64) -> i64 {
    (min as f64 * mpw as f64 / (7.0 * 1440.0)).round() as i64
}

/// Minutes as a stored duration (tenths of a minute).
pub(crate) fn min_to_tenths(min: i64) -> i64 {
    min * 10
}

fn f64_at(b: &[u8], o: usize) -> Option<f64> {
    b.get(o..o + 8).map(|s| f64::from_le_bytes(s.try_into().unwrap()))
}

/// Day number (days since 1983-12-31) as a date.
fn date_of(v: u16) -> NaiveDate {
    epoch().date() + Duration::days(v as i64)
}

/// The Microsoft Project version that saved the file (14 = 2010, 15 = 2013, 16 = 2016 and
/// later), from the root CompObj stream ("Microsoft.Project 16.0" and the like).
pub(crate) fn application_version(compobj: &[u8]) -> Option<u32> {
    let n = usize::try_from(i32_at(compobj, 28)?).ok()?;
    let s = std::str::from_utf8(compobj.get(32..32usize.checked_add(n)?)?).ok()?;
    let rest = &s[s.find("Project")? + 7..];
    let rest = rest.trim_start_matches(|c: char| c == ' ' || c == '.');
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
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
    // not trimmed, so names with leading or trailing spaces read back as they were written
    String::from_utf16_lossy(&v)
}

/// Most bytes worth copying out of a stream of `len` bytes. The records and values of a sound
/// file don't overlap, so they never add up to more than the stream; in a damaged file many
/// entries can point at the same bytes, and those past this are left out rather than copied
/// over and over.
pub(crate) fn copy_budget(len: usize) -> usize {
    len.saturating_mul(2).saturating_add(1 << 20)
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
        let category = u16_at(b, i + 20).unwrap_or(0);
        if category == 0x0B || category == 0x64 {
            // a yes/no flag kept as a bit of the record's meta data, not in the fixed data
            i += 28;
            continue;
        }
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
    let mut budget = copy_budget(data.len());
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
        if size < 0 || off.saturating_add(4 + size as usize) > data.len() || size as usize > budget {
            continue;
        }
        budget -= size as usize;
        vd.map.entry(uid).or_default().insert(typ, data[off + 4..off + 4 + size as usize].to_vec());
    }
    vd
}

/// Split FixedData into records using FixedMeta.
fn parse_fixed(meta: &[u8], data: &[u8]) -> Vec<Vec<u8>> {
    fixed_ranges(meta, data).into_iter().map(|(a, b)| data[a..b].to_vec()).collect()
}

/// FixedData records together with their FixedMeta items (which hold flags such as "deleted").
fn parse_fixed_with_meta(meta: &[u8], data: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    fixed_items(meta, data).into_iter().map(|(m, (a, b))| (m, data[a..b].to_vec())).collect()
}

/// FixedMeta items and the byte range of the FixedData record each describes.
pub(crate) fn fixed_items(meta: &[u8], data: &[u8]) -> Vec<(Vec<u8>, (usize, usize))> {
    let Some((isz, offs)) = fixed_layout(meta, data) else { return vec![] };
    let mut sorted = offs.clone();
    sorted.sort();
    sorted.dedup();
    let mut out = vec![];
    let mut budget = copy_budget(data.len());
    for (k, &o) in offs.iter().enumerate() {
        if o >= data.len() {
            continue;
        }
        let next = next_offset(&sorted, o, data.len());
        // many items at one offset in a damaged file would have the same bytes copied for each
        if next - o > budget {
            continue;
        }
        budget -= next - o;
        let item = meta.get(16 + k * isz..16 + (k + 1) * isz).unwrap_or(&[]).to_vec();
        out.push((item, (o, next)));
    }
    out
}

/// Where the record at `o` ends: at the next record's offset in `sorted` (sorted, no repeats),
/// or at the end of the data.
pub(crate) fn next_offset(sorted: &[usize], o: usize, len: usize) -> usize {
    sorted.get(sorted.partition_point(|&x| x <= o)).copied().unwrap_or(len).min(len)
}

/// Byte ranges of the FixedData records described by FixedMeta.
pub(crate) fn fixed_ranges(meta: &[u8], data: &[u8]) -> Vec<(usize, usize)> {
    fixed_items(meta, data).into_iter().map(|(_, r)| r).collect()
}

/// FixedMeta item size and the data offset of each item.
pub(crate) fn fixed_layout(meta: &[u8], data: &[u8]) -> Option<(usize, Vec<usize>)> {
    if meta.len() < 16 || u32_at(meta, 0) != Some(0xFADFADBA) {
        return None;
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
    best
}

/// The second meta block (Fixed2Meta) has an item for each FixedMeta item, in the same order:
/// its items by the FixedData offset of their record.
fn meta2_by_offset(meta: &[u8], data: &[u8], m2: &[u8]) -> HashMap<usize, Vec<u8>> {
    let mut out = HashMap::new();
    if let Some((_, offs)) = fixed_layout(meta, data) {
        let n = offs.len();
        if m2.len() > 16 && n > 0 && (m2.len() - 16) % n == 0 {
            let isz2 = (m2.len() - 16) / n;
            for (k, &o) in offs.iter().enumerate() {
                out.entry(o).or_insert_with(|| m2[16 + k * isz2..16 + (k + 1) * isz2].to_vec());
            }
        }
    }
    out
}

struct Ole {
    file: cfb::CompoundFile<std::io::Cursor<Vec<u8>>>,
}

impl Ole {
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let mut s = self.file.open_stream(path).ok()?;
        let mut v = vec![];
        s.read_to_end(&mut v).ok()?;
        Some(v)
    }
}

/// A .mpp file's container, opened to be written into. Reading is forgiving of damage, but
/// writing trusts the container's own bookkeeping (a MiniFAT longer than the mini stream made
/// the cfb crate index out of bounds and crash the app while saving). A container that doesn't
/// pass the strict checks is copied, storage by storage and stream by stream, into a new one,
/// which is then written into instead.
pub(crate) fn open_for_writing(bytes: Vec<u8>) -> std::io::Result<cfb::CompoundFile<std::io::Cursor<Vec<u8>>>> {
    use std::io::{Cursor, Write};
    if cfb::CompoundFile::open_strict(Cursor::new(&bytes[..])).is_ok() {
        return cfb::CompoundFile::open_strict(Cursor::new(bytes));
    }
    let mut src = cfb::CompoundFile::open(Cursor::new(bytes))?;
    let mut out = cfb::CompoundFile::create_with_version(src.version(), Cursor::new(Vec::new()))?;
    // parents come before their children
    let entries: Vec<_> = src.walk().map(|e| (e.path().to_path_buf(), e.is_storage(), *e.clsid(), e.state_bits())).collect();
    for (path, storage, clsid, bits) in entries {
        if path.parent().is_some() {
            if storage {
                out.create_storage(&path)?;
            } else {
                let mut data = vec![];
                src.open_stream(&path)?.read_to_end(&mut data)?;
                out.create_stream(&path)?.write_all(&data)?;
            }
        }
        if storage {
            out.set_storage_clsid(&path, clsid)?;
        }
        out.set_state_bits(&path, bits)?;
    }
    out.flush()?;
    cfb::CompoundFile::open_strict(Cursor::new(out.into_inner().into_inner()))
}

pub fn read_mpp(path: &Path) -> Result<Project, String> {
    let bytes = crate::storage::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Project".into());
    read_mpp_bytes(bytes, &stem)
}

/// Read a .mpp file held in memory; `stem` names the project when the file has no title.
pub fn read_mpp_bytes(bytes: Vec<u8>, stem: &str) -> Result<Project, String> {
    let file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).map_err(|e| format!("This file is not a readable .mpp file ({e})."))?;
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
    // Where some flags live depends on the version that saved the file (13 doesn't exist).
    let app = ole.read("/\u{1}CompObj").and_then(|b| application_version(&b)).unwrap_or(match dir.trim() {
        "19" => 9,
        "112" => 12,
        _ => 14,
    });
    let assn_fm = FIELD_MAP_ASSN.iter().find_map(|k| props.get(k)).map(|b| parse_field_map(b, 0x0F40));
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
    let mpw = props.get(&PROP_MINUTES_PER_WEEK).and_then(|b| i32_at(b, 0)).map(|m| m as i64).filter(|m| (60..=10080).contains(m)).unwrap_or(mpd * 5);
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
    let tmeta_raw = ole.read(&p("TBkndTask/FixedMeta")).unwrap_or_default();
    let tdata_raw = ole.read(&p("TBkndTask/FixedData")).unwrap_or_default();
    let tfixed: Vec<(Vec<u8>, &[u8], usize)> = fixed_items(&tmeta_raw, &tdata_raw).into_iter().map(|(m, (a, b))| (m, &tdata_raw[a..b], a)).collect();
    // The second meta block (Fixed2Meta) has an item for each FixedMeta item, in the same order;
    // it holds whether a task is manually scheduled.
    let tmeta2 = meta2_by_offset(&tmeta_raw, &tdata_raw, &ole.read(&p("TBkndTask/Fixed2Meta")).unwrap_or_default());
    let manual_bit: Option<(usize, u8)> = match app {
        14 => Some((8, 0x08)),
        15.. => Some((8, 0x80)),
        _ => None,
    };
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
        constraint: (u16, Option<NaiveDateTime>),
        priority: Option<u16>,
        actual: (Option<NaiveDateTime>, Option<NaiveDateTime>),
        task_type: Option<u16>,
        calendar: Option<i32>,
        deadline: Option<NaiveDateTime>,
        /// (effort driven, ignore resource calendar) where the file's version is known to store them
        flags: Option<(bool, bool)>,
        manual: bool,
        /// custom flags Flag1-20 that are set, as bits 0-19
        custom_flags: u32,
    }
    // Optional fields: read only where the file's field map places them in the fixed data.
    let tf = |id: u16| match task_fm.fixed.get(&id) {
        Some((0, o)) => Some(*o),
        _ => None,
    };
    let ts = |rec: &[u8], id: u16| tf(id).and_then(|o| timestamp_at(rec, o));
    let tu16 = |rec: &[u8], id: u16| tf(id).and_then(|o| u16_at(rec, o));
    let mut raws: BTreeMap<u32, Raw> = BTreeMap::new();
    let mut project_title = String::new();
    // a file holding only the project summary task is an empty project, not an unreadable one
    let mut saw_summary = false;
    for (meta, rec, at) in &tfixed {
        if rec.len() < need {
            continue;
        }
        if u32_at(meta, 0).is_some_and(|m| m & 2 != 0) {
            continue; // deleted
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
            saw_summary = true;
            continue;
        }
        let manual = manual_bit.zip(tmeta2.get(at)).is_some_and(|((i, mask), m2)| m2.get(i).is_some_and(|b| b & mask != 0));
        let mut start = timestamp_at(rec, off_start);
        let mut finish = timestamp_at(rec, off_finish);
        if manual && dir.trim() == "114" {
            if let Some(s) = ts(rec, F_TASK_MANUAL_START_14) {
                start = Some(s);
                finish = ts(rec, F_TASK_EARLY_FINISH).or(finish);
            }
        }
        if start.is_none() && name.trim().is_empty() {
            continue; // blank ("null") row
        }
        let dur_tenths = i32_at(rec, off_dur).unwrap_or(0).max(0) as i64;
        let dur = if tu16(rec, F_TASK_DURATION_UNITS).is_some_and(is_elapsed_unit) { elapsed_to_working(tenths_to_min(dur_tenths), mpw) } else { tenths_to_min(dur_tenths) };
        let level = u16_at(rec, off_outline).unwrap_or(1) as u32;
        let pct = u16_at(rec, off_pct).unwrap_or(0).min(100) as u8;
        let id = i32_at(rec, off_id).unwrap_or(uid);
        let ctype = tu16(rec, F_TASK_CONSTRAINT_TYPE).filter(|c| *c <= 7).unwrap_or(0);
        // Project 2000-2010 keep these flags in bits the 2013+ layout has moved; only those
        // positions are known for sure.
        let flags = if app <= 14 && meta.len() > 11 { Some((meta[11] & 0x10 != 0, meta[10] & 0x02 != 0)) } else { None };
        raws.insert(
            uid as u32,
            Raw {
                uid: uid as u32,
                id,
                name,
                start,
                finish,
                dur,
                pct,
                level: level.clamp(1, 60),
                constraint: (ctype, ts(rec, F_TASK_CONSTRAINT_DATE)),
                priority: tu16(rec, F_TASK_PRIORITY).filter(|v| *v <= 1000),
                actual: (ts(rec, F_TASK_ACTUAL_START), ts(rec, F_TASK_ACTUAL_FINISH)),
                task_type: tu16(rec, F_TASK_TYPE).filter(|v| *v <= 2),
                calendar: tf(F_TASK_CALENDAR).and_then(|o| i32_at(rec, o)).filter(|c| *c > 0),
                deadline: ts(rec, F_TASK_DEADLINE),
                flags,
                manual,
                custom_flags: (1..=20)
                    .filter(|&n| flag_bit(!is_old && dir.trim() == "114", app, n).is_some_and(|(o, bit)| u32_at(meta, o).is_some_and(|w| w & bit != 0)))
                    .fold(0, |acc, n| acc | 1 << (n - 1)),
            },
        );
    }
    if raws.is_empty() && !saw_summary {
        return Err("No tasks could be read from this .mpp file. It may be password protected or use an unsupported layout.".into());
    }
    let mut list: Vec<Raw> = raws.into_values().collect();
    list.sort_by_key(|r| (r.id, r.uid));

    // Tasks the file places before the project start (already started, manually scheduled, or
    // saved without recalculating) keep their dates: the plan begins early enough to hold them,
    // as when the same project is read from Project XML.
    let min_start = list.iter().filter_map(|r| r.start).min().map(|d| d.date());
    let start = match (props.get(&PROP_PROJECT_START).and_then(|b| timestamp_at(b, 0)).map(|d| d.date()), min_start) {
        (Some(a), Some(b)) => a.min(b),
        (a, b) => a.or(b).unwrap_or_else(|| chrono::Local::now().date_naive()),
    };
    let mut proj = Project::new_blank(start);
    proj.start = start;
    proj.name = if project_title.is_empty() {
        stem.to_string()
    } else {
        project_title
    };
    proj.source = version.into();
    proj.minutes_per_day = mpd;
    proj.minutes_per_week = mpw;
    proj.days_per_month = props.get(&PROP_DAYS_PER_MONTH).and_then(|b| u16_at(b, 0)).map(|d| d as i64).filter(|d| (1..=31).contains(d)).unwrap_or(20);
    let (calendars, cal_owner) = read_calendars(&mut ole, &dir, &props, app);
    if !calendars.is_empty() {
        let wanted = props.get(&PROP_CALENDAR_NAME).map(|b| utf16_string(b).trim().to_string()).filter(|s| !s.is_empty());
        let bases: Vec<&WorkCalendar> = calendars.iter().filter(|c| c.is_base()).collect();
        let pick = wanted
            .and_then(|w| bases.iter().find(|c| c.name.eq_ignore_ascii_case(&w)))
            .or_else(|| bases.iter().find(|c| c.name == "Standard"))
            .or_else(|| bases.first())
            .map(|c| c.uid);
        if let Some(uid) = pick {
            proj.calendar_uid = uid;
            proj.calendars = calendars;
        }
    }
    let cal_uids: HashSet<u32> = proj.calendars.iter().map(|c| c.uid).collect();
    let mut file_starts: HashMap<u32, NaiveDateTime> = HashMap::new();
    if let Some(c) = props.get(&PROP_CURRENCY_SYMBOL).map(|b| utf16_string(b).trim().to_string()).filter(|c| !c.is_empty() && c.chars().count() <= 5) {
        proj.currency = c;
    }
    proj.status_date = props.get(&PROP_STATUS_DATE).and_then(|b| timestamp_at(b, 0)).map(|d| d.date());
    // read so that saving the file again (which writes it) keeps it
    proj.manager = props.get(&PROP_MANAGER).map(|b| utf16_string(b)).unwrap_or_default();
    for r in &list {
        let mut t = Task::new(r.uid, if r.name.trim().is_empty() { "(unnamed task)" } else { &r.name }, r.dur);
        t.level = r.level;
        t.percent = r.pct;
        if let Some(s) = r.start {
            file_starts.insert(r.uid, s);
        }
        if r.dur == 0 {
            t.milestone = true;
        }
        t.constraint_type = ConstraintType::from_ms(r.constraint.0 as i64);
        t.constraint = if t.constraint_type.needs_date() { r.constraint.1 } else { None };
        if t.constraint_type.needs_date() && t.constraint.is_none() {
            t.constraint_type = ConstraintType::Asap;
        }
        if let Some(v) = r.priority {
            t.priority = v as u32;
        }
        if let Some(v) = r.task_type {
            t.task_type = TaskType::from_ms(v as i64);
        }
        if let Some((effort, ignore)) = r.flags {
            t.effort_driven = effort;
            t.ignore_resource_calendar = ignore;
        }
        t.calendar = r.calendar.map(|c| c as u32).filter(|c| cal_uids.contains(c));
        t.deadline = r.deadline;
        if r.manual {
            // a manually scheduled task stays where the file has it
            t.mode = TaskMode::Manual;
            t.manual_start = r.start;
        }
        // Progress implies an actual start (and 100 % an actual finish), as in Project.
        t.actual_start = r.actual.0.or(if r.pct > 0 { r.start } else { None });
        t.actual_finish = r.actual.1.or(if r.pct >= 100 { r.finish } else { None });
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

    // --- custom task fields (Text1, Cost2, Flag5 ...) that hold something, under the names the
    // project manager gave them ---
    let aliases: Vec<(u16, String)> = if tvar.wide {
        let tprops = ole.read(&p("TBkndTask/Props")).map(|b| parse_props(&b)).unwrap_or_default();
        tprops.get(&0x0440_0001).map(|d| parse_custom_aliases(d)).unwrap_or_default()
    } else {
        vec![]
    };
    // named fields first, as the file lists them, then the others in Project's order
    let mut ids: Vec<u16> = aliases.iter().map(|(id, _)| *id).collect();
    for id in custom_field_ids() {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let flags: HashMap<u32, u32> = list.iter().map(|r| (r.uid, r.custom_flags)).collect();
    for id in ids {
        let label = field_label(id);
        let alias = aliases.iter().find(|(a, _)| *a == id).map(|(_, n)| n.clone());
        let kind = CustomKind::of_field(&label);
        let values: Vec<Option<String>> = if kind == Some(CustomKind::Flag) {
            let n = label.trim_start_matches("Flag").parse::<u32>().unwrap_or(0);
            proj.tasks.iter().map(|t| Some(if flags.get(&t.uid).is_some_and(|f| f & (1 << (n - 1)) != 0) { FLAG_YES.to_string() } else { String::new() })).collect()
        } else {
            let Some(key) = (if tvar.wide { Some(id) } else { task_fm.var.get(&id).copied() }) else { continue };
            let raw: Vec<Option<&Vec<u8>>> = proj.tasks.iter().map(|t| tvar.map.get(&(t.uid as i32)).and_then(|m| m.get(&key))).collect();
            // a field this doesn't know the type of holds text, or numbers when every value looks like one
            let kind = kind.unwrap_or(if raw.iter().flatten().all(|b| b.len() == 8 && looks_like_number(b)) { CustomKind::Number } else { CustomKind::Text });
            raw.into_iter().map(|b| b.map(|b| custom_from_mpp(kind, b, mpd))).collect()
        };
        // a field nobody named is shown only when some task has a value in it
        let shown = if alias.is_some() { values.iter().any(|v| v.is_some()) } else { values.iter().flatten().any(|v| !is_blank_custom(v)) };
        if !shown {
            continue;
        }
        let numeric = values.iter().flatten().all(|v| v.is_empty() || v.parse::<f64>().is_ok()) && !matches!(kind, Some(CustomKind::Text | CustomKind::Date | CustomKind::Duration | CustomKind::Flag));
        let k = proj.custom_fields.len();
        proj.custom_fields.push(CustomField { name: alias.unwrap_or_else(|| label.clone()), field: label, field_id: 0x0B40_0000 + id as u32, numeric });
        for (row, v) in values.into_iter().enumerate() {
            proj.set_custom_value(row, k, v.unwrap_or_default());
        }
    }

    // each UID's row (the first task with it), as `index_of_uid` would find it
    let mut task_uids: HashMap<u32, usize> = HashMap::new();
    for (i, t) in proj.tasks.iter().enumerate() {
        task_uids.entry(t.uid).or_insert(i);
    }

    // --- links ---
    let cons = parse_fixed(&ole.read(&p("TBkndCons/FixedMeta")).unwrap_or_default(), &ole.read(&p("TBkndCons/FixedData")).unwrap_or_default());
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
    let (lag_at, units_at) = if new_votes > old_votes { (14, 18) } else { (16, 14) };
    let mut seen_links = HashSet::new();
    for rec in &cons {
        if rec.len() < 20 {
            continue;
        }
        let pred = i32_at(rec, 4).unwrap_or(-1);
        let succ = i32_at(rec, 8).unwrap_or(-1);
        let kind = u16_at(rec, 12).unwrap_or(1);
        let raw = i32_at(rec, lag_at).unwrap_or(0) as i64;
        let units = u16_at(rec, units_at).unwrap_or(0) & 0x1F;
        if pred < 1 || succ < 1 || kind > 3 || pred == succ {
            continue;
        }
        let (pred, succ) = (pred as u32, succ as u32);
        if !task_uids.contains_key(&pred) || !task_uids.contains_key(&succ) || !seen_links.insert((pred, succ)) {
            continue;
        }
        let lag = match units {
            // a % lag (in tenths of a percent, as in Project XML) is a share of the predecessor's duration
            19 | 20 => (proj.tasks[task_uids[&pred]].duration as f64 * raw as f64 / 1000.0).round() as i64,
            u if is_elapsed_unit(u) => elapsed_to_working(tenths_to_min(raw), mpw),
            _ => tenths_to_min(raw),
        };
        if let Some(&i) = task_uids.get(&succ) {
            proj.tasks[i].preds.push(Link { pred, kind: LinkType::from_ms(kind as i64), lag });
        }
    }
    // Remove links that would form loops (defensive).
    proj.drop_direct_cycles();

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
    let rmeta_raw = ole.read(&p("TBkndRsc/FixedMeta")).unwrap_or_default();
    let rdata_raw = ole.read(&p("TBkndRsc/FixedData")).unwrap_or_default();
    // the second meta block holds whether a resource that isn't a work resource is a cost resource
    let rmeta2 = meta2_by_offset(&rmeta_raw, &rdata_raw, &ole.read(&p("TBkndRsc/Fixed2Meta")).unwrap_or_default());
    let rf = |id: u16| match res_fm.fixed.get(&id) {
        Some((0, o)) => Some(*o),
        _ => None,
    };
    // The unique ID comes first up to Project 2010; from 2013 the ID comes first.
    let off_res_uid = rf(F_RES_UID).unwrap_or(if app >= 15 { 4 } else { 0 });
    // meta item, record and byte 8 of the second meta item
    type ResRec<'a> = (Vec<u8>, &'a [u8], Option<u8>);
    let mut res_recs: BTreeMap<i32, ResRec> = BTreeMap::new();
    for (meta, (a, b)) in fixed_items(&rmeta_raw, &rdata_raw) {
        let rec = &rdata_raw[a..b];
        if let Some(u) = i32_at(rec, off_res_uid).filter(|u| *u > 0) {
            res_recs.entry(u).or_insert((meta, rec, rmeta2.get(&a).and_then(|m| m.get(8)).copied()));
        }
    }
    let mut res_uids_in_fixed: Vec<i32> = res_recs.keys().copied().collect();
    if res_uids_in_fixed.is_empty() {
        res_uids_in_fixed = rvar.map.keys().copied().filter(|u| *u > 0).collect();
    }
    res_uids_in_fixed.sort();
    res_uids_in_fixed.dedup();
    for uid in res_uids_in_fixed {
        let Some(m) = rvar.map.get(&uid) else { continue };
        let name = m.get(&rname_key).map(|b| utf16_string(b)).unwrap_or_default();
        if name.trim().is_empty() {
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
        if let Some((meta, rec, meta2)) = res_recs.get(&uid) {
            let f = |id: u16| rf(id).and_then(|o| f64_at(rec, o)).filter(|v| v.is_finite() && *v >= 0.0);
            if let Some(v) = f(F_RES_RATE) {
                r.rate = v;
            }
            if let Some(v) = f(F_RES_MAX_UNITS) {
                r.max_units = v / 10000.0;
            }
            if let Some(v) = f(F_RES_COST_PER_USE) {
                r.cost_per_use = v / 100.0;
            }
            // Work or not: a flag bit whose place moved in Project 2013. One that isn't is a cost
            // resource (from Project 2007) when a bit of its second meta item says so, or else
            // a material resource.
            let work_bit = if app >= 15 { meta.get(12).map(|b| b & 0x10 != 0) } else { meta.get(9).map(|b| b & 0x02 != 0) };
            if work_bit == Some(false) {
                r.kind = if !is_old && meta2.is_some_and(|b| b & 0x10 != 0) { ResKind::Cost } else { ResKind::Material };
            }
        }
        r.calendar = cal_owner.get(&(uid as u32)).copied().filter(|c| cal_uids.contains(c));
        proj.resources.push(r);
    }
    let res_uids: HashSet<u32> = proj.resources.iter().map(|r| r.uid).collect();
    // Resource calendars carry their resource's name, as in Project. Those left over from
    // resources that are gone (or the placeholder "unassigned" resource) are dropped, as
    // Project's own XML export does.
    let owners: HashMap<u32, String> = proj.resources.iter().filter_map(|r| Some((r.calendar?, r.name.clone()))).collect();
    let task_cals: HashSet<u32> = proj.tasks.iter().filter_map(|t| t.calendar).collect();
    proj.calendars.retain(|c| c.is_base() || owners.contains_key(&c.uid) || task_cals.contains(&c.uid));
    for c in proj.calendars.iter_mut() {
        if c.name.is_empty() {
            c.name = owners.get(&c.uid).cloned().unwrap_or_else(|| format!("Calendar {}", c.uid));
        }
    }

    // --- assignments ---
    let afixed = parse_fixed_with_meta(
        &ole.read(&p("TBkndAssn/FixedMeta")).unwrap_or_default(),
        &ole.read(&p("TBkndAssn/FixedData")).unwrap_or_default(),
    );
    let af = |id: u16, dflt: Option<usize>| match assn_fm.as_ref().and_then(|m| m.fixed.get(&id)) {
        Some((0, o)) => Some(*o),
        Some(_) => None,
        None => dflt,
    };
    let (off_at, off_ar) = (af(F_ASSN_TASK, Some(4)).unwrap_or(4), af(F_ASSN_RES, Some(8)).unwrap_or(8));
    let (off_units, off_work) = (af(F_ASSN_UNITS, None), af(F_ASSN_WORK, None));
    let mut seen_assn = HashSet::new();
    for (meta, rec) in &afixed {
        if rec.len() < 100 && assn_fm.is_none() {
            continue;
        }
        if meta.first().is_some_and(|b| *b != 0) {
            continue; // deleted
        }
        let tu = i32_at(rec, off_at).unwrap_or(-1);
        let ru = i32_at(rec, off_ar).unwrap_or(-1);
        if tu < 1 || ru < 1 {
            continue;
        }
        let (tu, ru) = (tu as u32, ru as u32);
        if !task_uids.contains_key(&tu) || !res_uids.contains(&ru) || !seen_assn.insert((tu, ru)) {
            continue;
        }
        if let Some(&i) = task_uids.get(&tu) {
            let dur = proj.tasks[i].duration;
            let units = off_units.and_then(|o| f64_at(rec, o)).filter(|v| v.is_finite() && *v >= 0.0).map(|v| v / 10000.0).unwrap_or(1.0);
            let work = off_work.and_then(|o| f64_at(rec, o)).filter(|v| v.is_finite() && *v >= 0.0).map(|v| (v / 1000.0).round() as i64);
            let work = match (work, proj.res_by_uid(ru).map(|r| r.kind)) {
                (_, Some(ResKind::Material)) => 0,
                (Some(w), _) => w,
                (None, _) => (dur as f64 * units).round() as i64,
            };
            proj.tasks[i].assignments.push(Assignment::new(ru, units, work));
        }
    }

    proj.next_uid = proj.tasks.iter().map(|t| t.uid).max().unwrap_or(0) + 1;
    proj.next_res_uid = proj.resources.iter().map(|r| r.uid).max().unwrap_or(0) + 1;
    proj.schedule();
    // Summary tasks are computed from their children.
    for t in proj.tasks.iter_mut() {
        if t.summary {
            t.milestone = false;
        }
    }
    proj.keep_file_starts(&file_starts);
    Ok(proj)
}

/// Plain text from a note stored as RTF (unknown groups such as font tables are skipped).
pub fn rtf_to_text(b: &[u8]) -> String {
    let src = String::from_utf8_lossy(b).to_string();
    if !src.starts_with("{\\rtf") {
        return src.trim_matches(char::from(0)).trim().to_string();
    }
    let turkish = src.contains("\\fcharset162");
    let cyrillic = src.contains("\\ansicpg1251");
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
            0x91 | 0x92 => '\'',
            0x93 | 0x94 => '"',
            0x96 | 0x97 => '-',
            0x80.. if cyrillic => crate::mpx::CP1251.chars().nth((v - 0x80) as usize).unwrap_or('?'),
            0x80..=0x9F => crate::mpx::CP1252.chars().nth((v - 0x80) as usize).unwrap_or('?'),
            _ => v as char,
        }
    };
    let c: Vec<char> = src.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut depth = 0i32;
    let mut skip_depth: Option<i32> = None;
    let mut skip_chars = 0usize;
    // how many characters stand in for a \u character (\ucN), by group
    let mut uc: Vec<usize> = vec![1];
    // the first half of a character outside the Basic Multilingual Plane (a surrogate pair)
    let mut high: Option<u32> = None;
    while i < c.len() {
        let ch = c[i];
        match ch {
            '{' => {
                depth += 1;
                uc.push(uc.last().copied().unwrap_or(1));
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
                if uc.len() > 1 {
                    uc.pop();
                }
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
                if word == "bin" {
                    // binary data, which may hold anything, braces too
                    i = i.saturating_add(num.unwrap_or(0).max(0) as usize).min(c.len());
                    continue;
                }
                if word == "uc" {
                    if let (Some(n), Some(last)) = (num, uc.last_mut()) {
                        *last = n.clamp(0, 16) as usize;
                    }
                    continue;
                }
                if skip_depth.is_some() {
                    continue;
                }
                match word.as_str() {
                    "par" | "line" => out.push('\n'),
                    "tab" => out.push('\t'),
                    "u" => {
                        if let Some(v) = num {
                            let v = if v < 0 { v + 65536 } else { v } as u32;
                            match (high.take(), v) {
                                (_, 0xD800..=0xDBFF) => high = Some(v),
                                (Some(h), 0xDC00..=0xDFFF) => out.extend(char::from_u32(0x10000 + ((h - 0xD800) << 10) + (v - 0xDC00))),
                                _ => out.extend(char::from_u32(v)),
                            }
                            skip_chars = uc.last().copied().unwrap_or(1);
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

/// The longest custom field name read from a .mpp file; anything longer is taken for damaged data.
/// Names written to .mpp files are cut to this length.
pub(crate) const MAX_FIELD_NAME_CHARS: usize = 99;

/// Custom field names: a block length, the block (its own length, a count, then
/// field-type/offset pairs) and zero-terminated UTF-16 names at those offsets.
fn parse_custom_aliases(d: &[u8]) -> Vec<(u16, String)> {
    let mut out = vec![];
    let base = 4;
    let Some(count) = u32_at(d, 8) else { return out };
    let ends = text_ends(d, d.len());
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
        let end = ends.get(start).map_or(start, |&e| e as usize);
        // (a text too long to be a name isn't decoded)
        if end - start > 4 * MAX_FIELD_NAME_CHARS {
            continue;
        }
        let name = utf16_string(&d[start..end]);
        if !name.trim().is_empty() && name.chars().count() <= MAX_FIELD_NAME_CHARS {
            out.push(((ft & 0xFFFF) as u16, name));
        }
    }
    out
}

/// Where a zero-terminated UTF-16 text starting at each offset of `d` ends (in the first `end`
/// bytes): at the first two zero bytes an even number of bytes on, or at the end. Worked out for
/// every offset at once, so that a list of many texts is read in linear time.
pub(crate) fn text_ends(d: &[u8], end: usize) -> Vec<u32> {
    let end = end.min(d.len());
    let mut out = vec![0u32; end + 2];
    for i in (0..end + 2).rev() {
        out[i] = if i + 1 >= end || (d[i] == 0 && d[i + 1] == 0) { i as u32 } else { out[i + 2] };
    }
    out
}

fn looks_like_number(b: &[u8]) -> bool {
    let v = f64::from_le_bytes(b[..8].try_into().unwrap());
    v.is_finite() && (v == 0.0 || (v.abs() >= 1e-9 && v.abs() < 1e15))
}

/// The ids (low 16 bits) of Microsoft Project's custom task fields, in the order Project lists
/// them: Text1-30, Number1-20, Cost1-10, Date1-10, Start1-10, Finish1-10, Duration1-10, Flag1-20.
fn custom_field_ids() -> Vec<u16> {
    let order = ["Text", "Number", "Cost", "Date", "Start", "Finish", "Duration", "Flag"];
    let mut ids: Vec<(usize, u32, u16)> = (0..400u16)
        .filter_map(|id| {
            let name = task_field_name(id)?;
            let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
            Some((order.iter().position(|o| *o == base)?, name[base.len()..].parse().ok()?, id))
        })
        .collect();
    ids.sort();
    ids.into_iter().map(|(_, _, id)| id).collect()
}

/// A custom field's stored value, in the form its column shows: text in UTF-16, numbers and
/// costs (in cents) as doubles, dates as timestamps and durations in tenths of a minute.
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

/// Whether a custom value is what a field holds before anyone fills it in.
fn is_blank_custom(v: &str) -> bool {
    v.is_empty() || v.parse::<f64>().is_ok_and(|n| n == 0.0) || v == "0 days"
}

/// Where a file keeps custom flag FlagN (1-20) of a task: the offset of a 32-bit word in the
/// task's FixedMeta item and the bit in it. `mpp14` is for the Project 2010 and later format,
/// where the place also depends on the version that saved the file (`app`).
pub(crate) fn flag_bit(mpp14: bool, app: u32, n: u32) -> Option<(usize, u32)> {
    match (mpp14, app, n) {
        (_, _, 0) | (_, _, 21..) => None,
        (false, _, n) => Some((37, 0x20 << (n - 1))),
        (true, ..=14, n) => Some((35, 0x40 << (n - 1))),
        (true, _, 1..=10) => Some((24, 0x2 << (n - 1))),
        (true, _, n) => Some((33, 0x2 << (n - 11))),
    }
}

/// The underlying field name for a task field id, where it is a well-known custom field.
fn field_label(id: u16) -> String {
    task_field_name(id).unwrap_or_else(|| format!("Field {id}"))
}

/// One day block (60 bytes): 1 = use the default (base calendars) or the base calendar
/// (derived ones); otherwise up to five working periods, start and length in tenths of a minute.
fn day_block(d: &[u8], o: usize) -> Option<Option<Periods>> {
    let flag = u16_at(d, o)?;
    let n = u16_at(d, o + 2)? as usize;
    if flag == 1 {
        return Some(None);
    }
    let mut periods = vec![];
    for k in 0..n.min(5) {
        let start = u16_at(d, o + 8 + 2 * k)? as u32 / 10;
        let len = u32_at(d, o + 20 + 4 * k)? / 10;
        let end = (start + len).min(1440);
        if end > start {
            periods.push((start as u16, end as u16));
        }
    }
    crate::calendar::normalize(&mut periods);
    Some(Some(periods))
}

/// Exception working periods: `count` periods with starts (u16) at `starts` and lengths (u32) at `lens`.
fn exception_periods(d: &[u8], count: usize, starts: usize, lens: usize) -> Periods {
    let mut periods = vec![];
    for k in 0..count.min(5) {
        let (Some(s), Some(l)) = (u16_at(d, starts + 2 * k), u32_at(d, lens + 4 * k)) else { break };
        let (s, e) = (s as u32 / 10, (s as u32 / 10 + l / 10).min(1440));
        if e > s {
            periods.push((s as u16, e as u16));
        }
    }
    crate::calendar::normalize(&mut periods);
    periods
}

/// Exceptions of a Project 2007+ calendar: a count at 420, then 92-byte blocks (first and last
/// day, occurrences, working periods, recurrence ...) each followed by its name.
fn exceptions_12(d: &[u8]) -> Vec<CalException> {
    let mut out = vec![];
    let Some(count) = u16_at(d, 420) else { return out };
    let mut off = 424;
    for _ in 0..count {
        let (Some(a), Some(b), Some(name_len)) = (u16_at(d, off), u16_at(d, off + 2), u32_at(d, off + 88)) else { break };
        let occurrences = u16_at(d, off + 4).unwrap_or(0) as i64;
        let n_periods = u16_at(d, off + 14).unwrap_or(0) as usize;
        let periods = exception_periods(d, n_periods, off + 20, off + 32);
        // the length comes from the file and can be anything (sums are checked for 32-bit builds)
        let name = (off + 92).checked_add(name_len as usize).and_then(|e| d.get(off + 92..e)).map(utf16_string).unwrap_or_default();
        off = (name_len as usize).checked_next_multiple_of(4).and_then(|n| (off + 92).checked_add(n)).unwrap_or(usize::MAX).min(d.len());
        if a < 100 || b < a || b == 0xFFFF {
            continue;
        }
        let (from, to) = (date_of(a), date_of(b));
        let span = (to - from).num_days() + 1;
        let name = if name.is_empty() { "Exception".to_string() } else { name };
        if occurrences == span || (occurrences == 0 && span <= 31) {
            out.push(CalException { name, from, to, periods });
        } else if from.month() == to.month() && from.day() == to.day() && (to.year() - from.year() + 1) as i64 == occurrences {
            // the same day every year
            for y in from.year()..=to.year() {
                if let Some(day) = NaiveDate::from_ymd_opt(y, from.month(), from.day()) {
                    out.push(CalException { name: name.clone(), from: day, to: day, periods: periods.clone() });
                }
            }
        }
        // other recurring patterns are left out rather than guessed
    }
    out
}

/// Exceptions of a Project 2000-2003 calendar: a count at 0, then 64-byte blocks after the week.
fn exceptions_9(d: &[u8]) -> Vec<CalException> {
    let mut out = vec![];
    let Some(count) = u16_at(d, 0) else { return out };
    for k in 0..count as usize {
        let off = 4 + 7 * 60 + k * 64;
        let (Some(a), Some(b)) = (u16_at(d, off), u16_at(d, off + 2)) else { break };
        if a < 100 || b < a || b == 0xFFFF {
            continue;
        }
        let n = u16_at(d, off + 6).unwrap_or(0) as usize;
        out.push(CalException { name: "Exception".into(), from: date_of(a), to: date_of(b), periods: exception_periods(d, n, off + 12, off + 24) });
    }
    out
}

/// All calendars of the file, and which calendar belongs to which resource.
fn read_calendars(ole: &mut Ole, dir: &str, props: &HashMap<u32, Vec<u8>>, app: u32) -> (Vec<WorkCalendar>, HashMap<u32, u32>) {
    let p = |s: &str| format!("/{}/{}", dir, s);
    let old = dir.trim() == "19";
    let var = parse_var(&ole.read(&p("TBkndCal/VarMeta")).unwrap_or_default(), &ole.read(&p("TBkndCal/Var2Data")).unwrap_or_default());
    let recs = parse_fixed(&ole.read(&p("TBkndCal/FixedMeta")).unwrap_or_default(), &ole.read(&p("TBkndCal/FixedData")).unwrap_or_default());
    // The working hours that base calendar days "at default" use.
    let mut default_week: [Periods; 7] = std::array::from_fn(|d| if d == 0 || d == 6 { vec![] } else { crate::calendar::standard_day() });
    if let Some(b) = props.get(&PROP_DEFAULT_WEEK) {
        let base = if b.len() >= 424 { 4 } else { 0 };
        for (d, w) in default_week.iter_mut().enumerate() {
            if let Some(Some(periods)) = day_block(b, base + d * 60) {
                *w = periods;
            }
        }
    }
    let mut cals: Vec<WorkCalendar> = vec![];
    let mut seen = HashSet::new();
    let mut owner = HashMap::new();
    for rec in &recs {
        let (Some(a), Some(b), Some(c)) = (i32_at(rec, 0), i32_at(rec, 4), i32_at(rec, 8)) else { continue };
        let (uid, base, res) = if app >= 15 { (c, a, b) } else { (a, b, c) };
        if uid <= 0 || !seen.insert(uid) {
            continue;
        }
        let m = var.map.get(&uid);
        let name = m.and_then(|m| m.get(&CAL_NAME)).map(|b| utf16_string(b)).unwrap_or_default();
        let data = m.and_then(|m| m.get(if old { &CAL_DATA_9 } else { &CAL_DATA }));
        let derived = base > 0;
        let mut cal = WorkCalendar { uid: uid as u32, name, base: if derived { Some(base as u32) } else { None }, week: Default::default(), exceptions: vec![] };
        let wstart = if old { 4 } else { 0 };
        for d in 0..7 {
            let block = data.and_then(|data| day_block(data, wstart + d * 60)).unwrap_or(None);
            cal.week[d] = match block {
                Some(periods) => Some(periods),
                None if derived => None,
                None => Some(default_week[d].clone()),
            };
        }
        if let Some(data) = data {
            cal.exceptions = if old { exceptions_9(data) } else { exceptions_12(data) };
        }
        if derived && res > 0 {
            owner.insert(res as u32, uid as u32);
        }
        cals.push(cal);
    }
    // A calendar based on one that isn't there becomes a base calendar of its own.
    let base_uids: HashSet<u32> = cals.iter().filter(|c| c.is_base()).map(|c| c.uid).collect();
    for c in cals.iter_mut() {
        if c.base.is_some_and(|b| !base_uids.contains(&b)) {
            c.base = None;
            for d in 0..7 {
                if c.week[d].is_none() {
                    c.week[d] = Some(default_week[d].clone());
                }
            }
        }
        if c.name.is_empty() && c.is_base() {
            c.name = format!("Calendar {}", c.uid);
        }
    }
    (cals, owner)
}

/// If the expected key holds no text, pick the key that most tasks have text for.
fn pick_text_key(vd: &VarData, preferred: u16) -> u16 {
    let has = vd.map.values().filter(|m| m.get(&preferred).map(|b| !utf16_string(b).trim().is_empty()).unwrap_or(false)).count();
    if has > 0 {
        return preferred;
    }
    let mut counts: HashMap<u16, usize> = HashMap::new();
    for m in vd.map.values() {
        for (k, b) in m {
            let s = utf16_string(b);
            if !s.trim().is_empty() && s.chars().all(|c| !c.is_control()) && s.len() < 400 {
                *counts.entry(*k).or_default() += 1;
            }
        }
    }
    counts.into_iter().max_by_key(|(_, c)| *c).map(|(k, _)| k).unwrap_or(preferred)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    /// A file with one of its streams (under the project storage) changed by `f`.
    fn patch(bytes: Vec<u8>, stream: &str, f: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut cf = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
        let dir = cf.read_root_storage().find(|e| e.is_storage() && e.name().trim() == "114").unwrap().name().to_string();
        let path = format!("/{dir}/{stream}");
        let mut v = vec![];
        cf.open_stream(&path).unwrap().read_to_end(&mut v).unwrap();
        f(&mut v);
        cf.create_stream(&path).unwrap().write_all(&v).unwrap();
        cf.flush().unwrap();
        cf.into_inner().into_inner()
    }

    fn stream(bytes: &[u8], stream: &str) -> Vec<u8> {
        let mut ole = Ole { file: cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).unwrap() };
        ole.read(&format!("/   114/{stream}")).unwrap()
    }

    /// Two tasks, the second linked to the first.
    fn plan() -> Project {
        let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        let a = Task::new(1, "First", p.minutes_per_day * 2);
        let mut b = Task::new(2, "Second", p.minutes_per_day);
        b.preds.push(Link { pred: 1, kind: LinkType::FS, lag: 0 });
        p.tasks = vec![a, b];
        p.next_uid = 3;
        p.schedule();
        p
    }

    fn fixed_meta(count: usize, isz: usize, off: impl Fn(usize) -> u32) -> Vec<u8> {
        let mut m = 0xFADFADBAu32.to_le_bytes().to_vec();
        m.extend([0; 4]);
        m.extend((count as u32).to_le_bytes());
        m.extend([0; 4]);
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
        let mut meta = 0xFADFADBAu32.to_le_bytes().to_vec();
        meta.extend([0; 4]);
        meta.extend((n as u32).to_le_bytes());
        meta.extend([0; 12]);
        for k in 0..n {
            meta.extend(k.to_le_bytes());
            meta.extend(0u32.to_le_bytes());
            meta.extend(14u32.to_le_bytes());
        }
        let vd = parse_var(&meta, &data);
        let total: usize = vd.map.values().flat_map(|m| m.values()).map(|v| v.len()).sum();
        assert!(total <= copy_budget(data.len()), "{total} bytes copied");
        assert!(vd.map.contains_key(&0));
    }

    #[test]
    fn many_fixed_items_on_one_record_are_not_copied_over_and_over() {
        let data = vec![1u8; 1 << 20];
        let meta = fixed_meta(200_000, 16, |_| 0);
        let ranges = fixed_items(&meta, &data);
        let total: usize = ranges.iter().map(|(_, (a, b))| b - a).sum();
        assert!(total <= copy_budget(data.len()), "{total} bytes");
        assert!(!ranges.is_empty());
        let copied: usize = parse_fixed(&meta, &data).iter().map(|r| r.len()).sum();
        assert!(copied <= copy_budget(data.len()));
        // records at distinct offsets end where the next one starts
        let meta = fixed_meta(4, 16, |k| [0, 10, 10, 30][k]);
        assert_eq!(fixed_ranges(&meta, &[0; 40]), [(0, 10), (10, 30), (10, 30), (30, 40)]);
    }

    #[test]
    fn notes_with_characters_beyond_the_basic_plane_read_back() {
        let note = "Done 😀 and 𝄞 ok";
        assert_eq!(rtf_to_text(&crate::mppwrite::text_to_rtf(note)), note);
        // \ucN: N stand-in characters (none here); \bin data is skipped, braces and all
        assert_eq!(rtf_to_text(b"{\\rtf1\\uc0 A\\u55357\\u56832 B}"), "A😀B");
        assert_eq!(rtf_to_text(b"{\\rtf1\\uc2 A\\u233xyB}"), "AéB");
        assert_eq!(rtf_to_text(b"{\\rtf1 A{\\*\\blip\\bin4 }{\\x}B}"), "AB");
        assert_eq!(rtf_to_text(b"{\\rtf1 A\\bin3 {{{B}"), "AB");
    }

    #[test]
    fn lengths_from_the_file_dont_overflow() {
        let mut compobj = vec![0u8; 40];
        compobj[28..32].copy_from_slice(&(-8i32).to_le_bytes());
        assert_eq!(application_version(&compobj), None);
        compobj[28..32].copy_from_slice(&i32::MAX.to_le_bytes());
        assert_eq!(application_version(&compobj), None);
        // a calendar exception whose name length is as large as can be
        let mut d = vec![0u8; 424 + 92];
        d[420..422].copy_from_slice(&3u16.to_le_bytes());
        d[424..426].copy_from_slice(&200u16.to_le_bytes());
        d[426..428].copy_from_slice(&200u16.to_le_bytes());
        d[428..430].copy_from_slice(&1u16.to_le_bytes());
        d[424 + 88..424 + 92].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(exceptions_12(&d).len(), 1);
    }

    #[test]
    fn text_ends_match_a_scan() {
        let d: Vec<u8> = [65, 0, 0, 0, 66, 0, 67, 0, 0, 0, 0, 68, 0].to_vec();
        let ends = text_ends(&d, d.len());
        for (start, &end) in ends.iter().enumerate() {
            let mut stop = start;
            while stop + 1 < d.len() && !(d[stop] == 0 && d[stop + 1] == 0) {
                stop += 2;
            }
            assert_eq!(end as usize, stop, "{start}");
        }
    }

    #[test]
    fn many_custom_field_names_are_read_in_linear_time() {
        // 100,000 entries all pointing at one long text without an end
        let n = 100_000usize;
        let mut d = vec![0u8; 12];
        d[8..12].copy_from_slice(&(n as u32).to_le_bytes());
        let text_at = 12 + n * 8;
        for _ in 0..n {
            d.extend(0x0B40_0000u32.to_le_bytes());
            d.extend(((text_at - 4) as u32).to_le_bytes());
        }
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

    /// An elapsed duration ("2 edays") is stored in tenths of an elapsed minute; the plan holds its
    /// working share, as when it's read from Project XML. Saving it again (in place or rebuilt)
    /// writes working time with the plain unit.
    #[test]
    fn elapsed_durations_and_lags_are_read_as_their_working_share() {
        let p = plan();
        let built = crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p).unwrap();
        let props = parse_props(&stream(&built, "Props"));
        let fm = FIELD_MAP_TASK.iter().find_map(|k| props.get(k)).map(|b| parse_field_map(b, 0x0B40)).unwrap();
        let at = |id: u16| fm.fixed[&id].1;
        let meta = stream(&built, "TBkndTask/FixedMeta");
        let file = patch(built.clone(), "TBkndTask/FixedData", |data| {
            let ranges = fixed_ranges(&meta, data);
            let (a, _) = ranges.into_iter().find(|(a, _)| i32_at(data, a + at(F_TASK_UID)) == Some(1)).unwrap();
            data[a + at(F_TASK_DURATION)..][..4].copy_from_slice(&(2 * 1440 * 10i32).to_le_bytes());
            data[a + at(F_TASK_DURATION_UNITS)..][..2].copy_from_slice(&8u16.to_le_bytes());
        });
        let cmeta = stream(&file, "TBkndCons/FixedMeta");
        // the template keeps lag units at 14 and the lag at 16
        let with_lag = |units: u16, lag: i32| {
            patch(file.clone(), "TBkndCons/FixedData", |data| {
                let (a, _) = fixed_ranges(&cmeta, data)[0];
                data[a + 14..a + 16].copy_from_slice(&units.to_le_bytes());
                data[a + 16..a + 20].copy_from_slice(&lag.to_le_bytes());
            })
        };
        let mpw = p.minutes_per_week;
        let q = read_mpp_bytes(with_lag(8, 1440 * 10), "x").unwrap();
        assert_eq!(q.tasks[0].duration, (2.0 * 1440.0 * mpw as f64 / 10080.0).round() as i64);
        assert_eq!(q.tasks[1].preds[0].lag, (1440.0 * mpw as f64 / 10080.0).round() as i64);
        // a % lag (tenths of a percent) is a share of the predecessor's duration
        let r = read_mpp_bytes(with_lag(19, 500), "x").unwrap();
        assert_eq!(r.tasks[1].preds[0].lag, (q.tasks[0].duration as f64 / 2.0).round() as i64);

        // rebuilt from the file
        let src = with_lag(8, 1440 * 10);
        let rebuilt = crate::mppbuild::build_mpp(crate::mppbuild::Template::Original(&src, &q), &q).unwrap();
        assert_eq!(read_mpp_bytes(rebuilt, "x").unwrap().tasks[0].duration, q.tasks[0].duration);
        // changed in place
        let mut e = q.clone();
        e.tasks[0].duration += 60;
        e.schedule();
        let (saved, _, _) = crate::mppwrite::write_mpp_bytes(src, &q, &e).unwrap();
        assert_eq!(read_mpp_bytes(saved, "x").unwrap().tasks[0].duration, e.tasks[0].duration);
    }
}
