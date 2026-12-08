//! Writing whole .mpp files in the format of Project 2010 and later (which every current version
//! of Microsoft Project opens and saves).
//!
//! A .mpp file holds far more than the plan: views, tables, filters, groups, reports and hundreds
//! of settings that only Microsoft Project knows how to fill in. So a file is built from a
//! template that Microsoft Project saved, either the file the plan was opened from or the empty
//! project built into PlanDeck. Everything in the template is kept except the tables that hold the
//! plan (tasks, resources, assignments, links and calendars), which are rebuilt from it, and the
//! project settings PlanDeck edits. Each record starts as a copy of a record of the same kind in
//! the template (the record of the same task, resource or link when there is one), so the values
//! PlanDeck doesn't model keep the ones Microsoft Project gave them.

use crate::calendar::Periods;
use crate::model::*;
use crate::mpp::{application_version, copy_budget, epoch, fixed_layout, i32_at, is_elapsed_unit, min_to_tenths, next_offset, parse_props, text_ends, u16_at, u32_at, FIELD_MAP_ASSN, FIELD_MAP_RES, FIELD_MAP_TASK, MAX_FIELD_NAME_CHARS};
use crate::mppwrite::{text_to_rtf, timestamp_bytes, utf16_bytes};
use chrono::{NaiveDate, NaiveDateTime};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Cursor, Read, Write};

/// The empty project new .mpp files are built from: a file saved by Microsoft Project that holds
/// one task of each kind (summary, task, milestone), a work and a material resource, an
/// assignment, a link and a base and a resource calendar to start new records from.
pub const SEED: &[u8] = include_bytes!("../assets/new-project.mpp");

// ---- field ids (low 16 bits of Microsoft Project's field ids) ----

// tasks
const T_WORK: u16 = 0;
const T_ACTUAL_WORK: u16 = 2;
const T_REMAINING_WORK: u16 = 4;
const T_COST: u16 = 5;
const T_ACTUAL_COST: u16 = 7;
const T_FIXED_COST: u16 = 8;
const T_REMAINING_COST: u16 = 10;
const T_NAME: u16 = 14;
const T_NOTES: u16 = 15;
const T_WBS: u16 = 16;
const T_CONSTRAINT_TYPE: u16 = 17;
const T_CONSTRAINT_DATE: u16 = 18;
const T_LEVELING_DELAY: u16 = 20;
const T_FREE_SLACK: u16 = 21;
const T_ID: u16 = 23;
const T_PRIORITY: u16 = 25;
const T_BASELINE_DURATION: u16 = 27;
const T_ACTUAL_DURATION: u16 = 28;
const T_DURATION: u16 = 29;
const T_REMAINING_DURATION: u16 = 31;
const T_PERCENT: u16 = 32;
const T_PERCENT_WORK: u16 = 33;
const T_START: u16 = 35;
const T_FINISH: u16 = 36;
const T_EARLY_START: u16 = 37;
const T_EARLY_FINISH: u16 = 38;
const T_LATE_START: u16 = 39;
const T_LATE_FINISH: u16 = 40;
/// The start Project 2010 and later show for a manually scheduled task (see mpp.rs).
const T_MANUAL_START: u16 = 387;
const T_ACTUAL_START: u16 = 41;
const T_ACTUAL_FINISH: u16 = 42;
const T_BASELINE_START: u16 = 43;
const T_BASELINE_FINISH: u16 = 44;
const T_UID: u16 = 86;
const T_CREATED: u16 = 93;
const T_RESUME: u16 = 99;
const T_STOP: u16 = 100;
const T_TYPE: u16 = 128;
const T_PARENT: u16 = 160;
const T_BASELINE_DURATION_UNITS: u16 = 179;
const T_DURATION_UNITS: u16 = 181;
const T_OUTLINE_LEVEL: u16 = 249;
const T_CALENDAR: u16 = 401;
const T_DEADLINE: u16 = 437;
const T_START_SLACK: u16 = 438;
const T_FINISH_SLACK: u16 = 439;
const T_GUID: u16 = 1143;
const T_SEQUENCE: u16 = 1145;
const T_PARENT_GUID: u16 = 1151;
const T_MANUAL_DURATION: u16 = 1288;
const T_MANUAL_DURATION_UNITS: u16 = 1289;
// resources
const R_ID: u16 = 0;
const R_NAME: u16 = 1;
const R_INITIALS: u16 = 2;
const R_GROUP: u16 = 3;
const R_MAX_UNITS: u16 = 4;
const R_RATE: u16 = 6;
const R_ACTUAL_COST: u16 = 11;
const R_COST: u16 = 12;
const R_WORK: u16 = 13;
const R_ACTUAL_WORK: u16 = 14;
const R_COST_PER_USE: u16 = 18;
const R_REMAINING_COST: u16 = 21;
const R_REMAINING_WORK: u16 = 22;
const R_PEAK: u16 = 26;
const R_UID: u16 = 27;
const R_REGULAR_WORK: u16 = 38;
const R_GUID: u16 = 728;
const R_CALENDAR_GUID: u16 = 729;
const R_SEQUENCE: u16 = 730;
// assignments
const A_UID: u16 = 0;
const A_TASK: u16 = 1;
const A_RES: u16 = 2;
const A_UNITS: u16 = 7;
const A_WORK: u16 = 8;
const A_ACTUAL_WORK: u16 = 10;
const A_REGULAR_WORK: u16 = 11;
const A_REMAINING_WORK: u16 = 12;
const A_START: u16 = 20;
const A_FINISH: u16 = 21;
const A_ACTUAL_START: u16 = 22;
const A_ACTUAL_FINISH: u16 = 23;
const A_DELAY: u16 = 25;
const A_COST: u16 = 26;
const A_ACTUAL_COST: u16 = 28;
const A_REMAINING_COST: u16 = 29;
const A_PERCENT_WORK: u16 = 43;
const A_CREATED: u16 = 634;
const A_GUID: u16 = 636;
const A_TASK_GUID: u16 = 637;
const A_RES_GUID: u16 = 638;
/// variable data: timephased remaining and actual regular work
const A_TIMEPHASED_REMAINING: u16 = 49;
const A_TIMEPHASED_ACTUAL: u16 = 50;
// calendars (variable data keys)
const C_NAME: u16 = 1;
const C_DATA: u16 = 8;

// ---- project properties ----
const P_COMPANY: u32 = 37748736;
const P_MANAGER: u32 = 37748737;
const P_START: u32 = 37748738;
const P_FINISH: u32 = 37748739;
const P_TITLE: u32 = 37748744;
const P_AUTHOR: u32 = 37748748;
const P_CALENDAR_NAME: u32 = 37748750;
const P_CURRENCY_SYMBOL: u32 = 37748752;
const P_MINUTES_PER_DAY: u32 = 37748765;
const P_MINUTES_PER_WEEK: u32 = 37748766;
const P_GUID: u32 = 37748777;
const P_STATUS_DATE: u32 = 37748805;
const P_DAYS_PER_MONTH: u32 = 37753743;
const P_CURRENCY_CODE: u32 = 37753787;
/// In Props14: where the file was last saved.
const P14_PATH: u32 = 893386760;

/// Duration units as Microsoft Project stores them.
const UNIT_HOURS: u16 = 5;
const UNIT_DAYS: u16 = 7;

// ---------------------------------------------------------------------------
// Small encoders
// ---------------------------------------------------------------------------

type Guid = [u8; 16];

/// A new random GUID (version 4).
fn new_guid() -> Guid {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // (chrono rather than SystemTime, which the browser build doesn't have)
    let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let state = std::collections::hash_map::RandomState::new();
    let mut g = [0u8; 16];
    for (k, chunk) in g.chunks_mut(8).enumerate() {
        let mut h = state.build_hasher();
        h.write_u64(nanos);
        h.write_u64(n);
        h.write_usize(k);
        chunk.copy_from_slice(&h.finish().to_le_bytes());
    }
    g[7] = (g[7] & 0x0F) | 0x40;
    g[8] = (g[8] & 0x3F) | 0x80;
    g
}

fn ts(d: Option<NaiveDateTime>) -> Vec<u8> {
    timestamp_bytes(d).to_vec()
}

fn tenths(min: i64) -> Vec<u8> {
    (min_to_tenths(min).clamp(i32::MIN as i64, i32::MAX as i64) as i32).to_le_bytes().to_vec()
}

fn f64b(v: f64) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn i32b(v: i32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn u16b(v: u16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// Text as the project properties keep it: UTF-16 with two terminating NULs.
fn prop_text(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    v.extend([0, 0, 0, 0]);
    v
}

/// Days since Microsoft Project's epoch, as calendar exceptions keep dates.
fn day_number(d: NaiveDate) -> u16 {
    (d - epoch().date()).num_days().clamp(0, 65534) as u16
}

// ---------------------------------------------------------------------------
// Field maps
// ---------------------------------------------------------------------------

/// Where each field lives in a table's records: block 0 is FixedData, block 1 Fixed2Data.
/// A field can be kept in more than one place.
#[derive(Default)]
struct Layout {
    fixed: HashMap<u16, Vec<(u8, usize)>>,
}

impl Layout {
    fn parse(b: &[u8], prefix: u32) -> Layout {
        let mut lay = Layout::default();
        let mut block: u8 = 0;
        let mut last = 0usize;
        let mut i = 0;
        while i + 28 <= b.len() {
            let off = u16_at(b, i + 4).unwrap_or(0xFFFF);
            let ft = u32_at(b, i + 12).unwrap_or(0);
            let category = u16_at(b, i + 20).unwrap_or(0);
            if category != 0x0B && category != 0x64 && off != 0xFFFF {
                if (off as usize) < last {
                    block = block.saturating_add(1);
                }
                last = off as usize;
                if ft >> 16 == prefix {
                    let at = (block, off as usize);
                    let v = lay.fixed.entry((ft & 0xFFFF) as u16).or_default();
                    if !v.contains(&at) {
                        v.push(at);
                    }
                }
            }
            i += 28;
        }
        lay
    }

    fn has(&self, field: u16) -> bool {
        self.fixed.contains_key(&field)
    }

    fn get(&self, rec: &Rec, field: u16, len: usize) -> Option<Vec<u8>> {
        let &(blk, off) = self.fixed.get(&field)?.first()?;
        let buf = if blk == 0 { &rec.data } else { &rec.data2 };
        buf.get(off..off + len).map(|s| s.to_vec())
    }

    fn get_i32(&self, rec: &Rec, field: u16) -> Option<i32> {
        self.get(rec, field, 4).and_then(|b| i32_at(&b, 0))
    }

    fn put(&self, rec: &mut Rec, field: u16, bytes: &[u8]) {
        let Some(places) = self.fixed.get(&field) else {
            return;
        };
        for &(blk, off) in places {
            let buf = if blk == 0 { &mut rec.data } else { &mut rec.data2 };
            if off + bytes.len() <= buf.len() {
                buf[off..off + bytes.len()].copy_from_slice(bytes);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

/// One record of a table: its FixedMeta item and FixedData bytes, the same for the second
/// fixed block, and its variable data by field.
#[derive(Clone, Default)]
struct Rec {
    meta: Vec<u8>,
    data: Vec<u8>,
    meta2: Vec<u8>,
    data2: Vec<u8>,
    var: BTreeMap<u16, Vec<u8>>,
    uid: Option<i32>,
}

/// A table (TBkndTask, TBkndRsc ...) as read from the template.
struct Table {
    name: &'static str,
    hdr: Vec<u8>,
    hdr2: Option<Vec<u8>>,
    vhdr: Option<Vec<u8>>,
    has_var_data: bool,
    var_prefix: u32,
    /// Placeholder records Microsoft Project keeps at the start of some tables.
    front: Vec<Rec>,
    recs: Vec<Rec>,
}

struct File {
    cf: cfb::CompoundFile<Cursor<Vec<u8>>>,
    dir: String,
}

impl File {
    fn path(&self, s: &str) -> String {
        format!("/{}/{}", self.dir, s)
    }
    fn read(&mut self, s: &str) -> Option<Vec<u8>> {
        let mut st = self.cf.open_stream(self.path(s)).ok()?;
        let mut v = vec![];
        st.read_to_end(&mut v).ok()?;
        Some(v)
    }
    fn read_root(&mut self, s: &str) -> Option<Vec<u8>> {
        let mut st = self.cf.open_stream(s).ok()?;
        let mut v = vec![];
        st.read_to_end(&mut v).ok()?;
        Some(v)
    }
    fn write(&mut self, s: &str, data: &[u8]) -> Result<(), String> {
        self.write_root(&self.path(s), data)
    }
    fn write_root(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        let mut st = self.cf.create_stream(path).map_err(|e| format!("Couldn't write the .mpp file: {e}"))?;
        st.write_all(data).map_err(|e| format!("Couldn't write the .mpp file: {e}"))?;
        Ok(())
    }
}

/// Records of a fixed block: (meta item, data) per item, in item order.
fn fixed_items(meta: &[u8], data: &[u8], isz: usize, offs: &[usize]) -> Vec<(Vec<u8>, Vec<u8>, usize)> {
    let mut sorted = offs.to_vec();
    sorted.sort();
    sorted.dedup();
    let mut seen = HashSet::new();
    let mut budget = copy_budget(data.len());
    offs.iter()
        .enumerate()
        .map(|(k, &o)| {
            let item = meta.get(16 + k * isz..16 + (k + 1) * isz).unwrap_or(&[]).to_vec();
            let end = next_offset(&sorted, o, data.len());
            // a record is copied once: further items at its offset (which `read_table` drops, or
            // which a damaged file repeats many times) get no data
            let rec = if o < end && seen.insert(o) && end - o <= budget {
                budget -= end - o;
                data[o..end].to_vec()
            } else {
                vec![]
            };
            (item, rec, o)
        })
        .collect()
}

/// Read a table. `uid_of` finds a record's unique id; `deleted` tells records Project marked as
/// deleted, which are dropped.
fn read_table(f: &mut File, name: &'static str, uid_of: &dyn Fn(&Rec) -> Option<i32>, deleted: &dyn Fn(&Rec) -> bool) -> Result<Table, String> {
    let meta = f.read(&format!("{name}/FixedMeta")).ok_or_else(|| format!("The template has no {name} table."))?;
    let data = f.read(&format!("{name}/FixedData")).unwrap_or_default();
    if meta.len() < 16 || u32_at(&meta, 0) != Some(0xFADFADBA) {
        return Err(format!("The {name} table of the template has an unexpected layout."));
    }
    let (isz, offs) = fixed_layout(&meta, &data).unwrap_or((0, vec![]));
    let items = if isz > 0 { fixed_items(&meta, &data, isz, &offs) } else { vec![] };
    let meta2 = f.read(&format!("{name}/Fixed2Meta"));
    let data2 = f.read(&format!("{name}/Fixed2Data")).unwrap_or_default();
    let items2 = match &meta2 {
        Some(m2) if m2.len() > 16 && !items.is_empty() => {
            let body = m2.len() - 16;
            let n = items.len();
            let isz2 = if body % n == 0 { body / n } else { fixed_layout(m2, &data2).map(|l| l.0).unwrap_or(0) };
            if isz2 == 0 {
                vec![]
            } else {
                let offs2: Vec<usize> = (0..body / isz2).map(|k| u32_at(m2, 16 + k * isz2 + 4).unwrap_or(0) as usize).collect();
                fixed_items(m2, &data2, isz2, &offs2)
            }
        }
        _ => vec![],
    };
    let vmeta = f.read(&format!("{name}/VarMeta"));
    let vdata = f.read(&format!("{name}/Var2Data"));
    let mut var: HashMap<i32, BTreeMap<u16, Vec<u8>>> = HashMap::new();
    let mut var_prefix = 0u32;
    if let (Some(vm), Some(vd)) = (&vmeta, &vdata) {
        if vm.len() >= 24 && u32_at(vm, 0) == Some(0xFADFADBA) {
            let n = u32_at(vm, 8).unwrap_or(0) as usize;
            let mut budget = copy_budget(vd.len());
            for k in 0..n {
                let e = 24 + k * 12;
                let (Some(uid), Some(off), Some(typ)) = (i32_at(vm, e), u32_at(vm, e + 4), u32_at(vm, e + 8)) else {
                    break;
                };
                var_prefix = typ >> 16;
                let off = off as usize;
                let Some(size) = i32_at(vd, off) else {
                    continue;
                };
                // (values past the budget are entries of a damaged file pointing at the same bytes)
                if size < 0 || off.saturating_add(4 + size as usize) > vd.len() || size as usize > budget {
                    continue;
                }
                budget -= size as usize;
                var.entry(uid).or_default().insert((typ & 0xFFFF) as u16, vd[off + 4..off + 4 + size as usize].to_vec());
            }
        }
    }
    let mut seen = HashSet::new();
    let mut front = vec![];
    let mut recs = vec![];
    let mut seen_uid = HashSet::new();
    for (k, (item, rec, o)) in items.into_iter().enumerate() {
        if !seen.insert(o) {
            continue;
        }
        let (item2, rec2) = items2.get(k).map(|(m, d, _)| (m.clone(), d.clone())).unwrap_or_default();
        let mut r = Rec { meta: item, data: rec, meta2: item2, data2: rec2, var: BTreeMap::new(), uid: None };
        if r.meta.first().is_some_and(|b| b & 0x04 != 0) && recs.is_empty() {
            front.push(r);
            continue;
        }
        if deleted(&r) {
            continue;
        }
        r.uid = uid_of(&r);
        if let Some(u) = r.uid {
            if !seen_uid.insert(u) {
                continue;
            }
            r.var = var.remove(&u).unwrap_or_default();
        }
        recs.push(r);
    }
    Ok(Table {
        name,
        hdr: meta[..16].to_vec(),
        hdr2: meta2.map(|m| m[..16.min(m.len())].to_vec()),
        vhdr: vmeta.filter(|m| m.len() >= 24).map(|m| m[..24].to_vec()),
        has_var_data: vdata.is_some(),
        var_prefix,
        front,
        recs,
    })
}

/// Write a table's streams with the given records (placeholders first).
fn write_table(f: &mut File, t: &Table, recs: &[Rec], default_prefix: u32) -> Result<(), String> {
    let all: Vec<&Rec> = t.front.iter().chain(recs.iter()).collect();
    let mut meta = t.hdr.clone();
    let mut data = vec![];
    for r in &all {
        let mut item = r.meta.clone();
        if item.len() >= 8 {
            item[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        }
        meta.extend(item);
        data.extend(&r.data);
    }
    meta[8..12].copy_from_slice(&(all.len() as u32).to_le_bytes());
    meta[12..16].copy_from_slice(&(data.len() as u32).to_le_bytes());
    f.write(&format!("{}/FixedMeta", t.name), &meta)?;
    f.write(&format!("{}/FixedData", t.name), &data)?;
    if let Some(h2) = &t.hdr2 {
        let mut meta2 = h2.clone();
        let mut data2 = vec![];
        let isz2 = all.iter().map(|r| r.meta2.len()).max().unwrap_or(0);
        for r in &all {
            let mut item = r.meta2.clone();
            item.resize(isz2, 0);
            if item.len() >= 8 {
                item[4..8].copy_from_slice(&(data2.len() as u32).to_le_bytes());
            }
            meta2.extend(item);
            data2.extend(&r.data2);
        }
        if meta2.len() >= 16 {
            meta2[8..12].copy_from_slice(&(all.len() as u32).to_le_bytes());
            meta2[12..16].copy_from_slice(&(data2.len() as u32).to_le_bytes());
        }
        f.write(&format!("{}/Fixed2Meta", t.name), &meta2)?;
        f.write(&format!("{}/Fixed2Data", t.name), &data2)?;
    }
    if let Some(vh) = &t.vhdr {
        let prefix = if t.var_prefix != 0 { t.var_prefix } else { default_prefix };
        let mut entries: Vec<(i32, u16, &Vec<u8>)> = vec![];
        for r in recs {
            if let Some(u) = r.uid {
                for (k, v) in &r.var {
                    entries.push((u, *k, v));
                }
            }
        }
        entries.sort_by_key(|e| (e.0, e.1));
        let mut vmeta = vh.clone();
        let mut vdata: Vec<u8> = vec![];
        for (u, k, v) in &entries {
            vmeta.extend(u.to_le_bytes());
            vmeta.extend((vdata.len() as u32).to_le_bytes());
            vmeta.extend(((prefix << 16) | *k as u32).to_le_bytes());
            vdata.extend((v.len() as i32).to_le_bytes());
            vdata.extend(v.iter());
        }
        vmeta[8..12].copy_from_slice(&(entries.len() as u32).to_le_bytes());
        vmeta[20..24].copy_from_slice(&(vdata.len() as u32).to_le_bytes());
        f.write(&format!("{}/VarMeta", t.name), &vmeta)?;
        if t.has_var_data || !vdata.is_empty() {
            f.write(&format!("{}/Var2Data", t.name), &vdata)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Project properties
// ---------------------------------------------------------------------------

/// A Props stream with values replaced in place. Some Props streams end with a trailer after
/// the entries (Props14 keeps the name of who last saved the file there); `trailer` replaces it.
fn edit_props(b: &[u8], changes: &HashMap<u32, Vec<u8>>, trailer: Option<&[u8]>) -> Vec<u8> {
    if b.len() < 16 {
        return b.to_vec();
    }
    let count = u16_at(b, 12).unwrap_or(0) as usize;
    let mut out = b[..16].to_vec();
    let mut i = 16;
    let mut n = 0;
    while n < count && i + 12 <= b.len() {
        let size = i32_at(b, i).unwrap_or(0);
        let key = u32_at(b, i + 4).unwrap_or(0);
        if size < 0 || i + 12 + size as usize > b.len() {
            break;
        }
        let value = &b[i + 12..i + 12 + size as usize];
        let value = changes.get(&key).map(|v| v.as_slice()).unwrap_or(value);
        out.extend((value.len() as i32).to_le_bytes());
        out.extend(&b[i + 4..i + 12]);
        out.extend(value);
        if value.len() % 2 != 0 {
            out.push(0);
        }
        i += 12 + size as usize;
        if size % 2 != 0 {
            i += 1;
        }
        n += 1;
    }
    let entries_end = out.len();
    match trailer {
        Some(t) if i < b.len() => out.extend(t),
        _ => out.extend(&b[i.min(b.len())..]),
    }
    // the header holds a length less four bytes, twice: of the whole stream, or of the entries
    for at in [0, 4] {
        let old = u32_at(b, at);
        let new = if old == Some(b.len() as u32 - 4) {
            Some(out.len() as u32 - 4)
        } else if old == Some(i as u32 - 4) {
            Some(entries_end as u32 - 4)
        } else {
            None
        };
        if let Some(v) = new {
            out[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    out
}

/// The trailer of Props14 naming who last saved the file.
fn saved_by_trailer(old: &[u8], name: &str) -> Vec<u8> {
    let text: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    // count, then a property key, then the name's length and the name
    let key = old.get(4..8).map(|k| k.to_vec()).unwrap_or_else(|| 0x3540_000Bu32.to_le_bytes().to_vec());
    let mut t = 1u32.to_le_bytes().to_vec();
    t.extend(key);
    t.extend((text.len() as u32).to_le_bytes());
    t.extend(text);
    t
}

/// The currency code that goes with a currency symbol.
fn currency_code(symbol: &str) -> Option<&'static str> {
    Some(match symbol.trim() {
        "$" => "USD",
        "€" => "EUR",
        "£" => "GBP",
        "₺" | "TL" => "TRY",
        "¥" => "JPY",
        "₹" => "INR",
        "CHF" => "CHF",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Summary information (the document properties Windows and Project show)
// ---------------------------------------------------------------------------

fn property_set(fmtid: Guid, props: &[(u32, PropValue)]) -> Vec<u8> {
    let mut section = vec![];
    let mut values = vec![];
    let head = 8 + props.len() * 8;
    for (id, v) in props {
        section.extend(id.to_le_bytes());
        section.extend(((head + values.len()) as u32).to_le_bytes());
        match v {
            PropValue::I2(n) => {
                values.extend(2u32.to_le_bytes());
                values.extend(n.to_le_bytes());
                values.extend([0, 0]);
            }
            PropValue::Text(s) => {
                let bytes: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
                values.extend(0x1Eu32.to_le_bytes());
                values.extend(((bytes.len() + 1) as u32).to_le_bytes());
                values.extend(&bytes);
                values.push(0);
                while values.len() % 4 != 0 {
                    values.push(0);
                }
            }
        }
    }
    let mut sec = ((head + values.len()) as u32).to_le_bytes().to_vec();
    sec.extend((props.len() as u32).to_le_bytes());
    sec.extend(section);
    sec.extend(values);
    let mut out = vec![0xFE, 0xFF, 0, 0];
    out.extend(0x0002_0006u32.to_le_bytes()); // Windows, version 6
    out.extend([0u8; 16]);
    out.extend(1u32.to_le_bytes());
    out.extend(fmtid);
    out.extend(48u32.to_le_bytes());
    out.extend(sec);
    out
}

enum PropValue {
    I2(u16),
    Text(String),
}

fn guid_from_str(s: &str) -> Guid {
    let hex: Vec<u8> = s.bytes().filter(|c| c.is_ascii_hexdigit()).collect();
    let mut b = [0u8; 16];
    for (k, byte) in b.iter_mut().enumerate() {
        *byte = u8::from_str_radix(std::str::from_utf8(&hex[k * 2..k * 2 + 2]).unwrap_or("00"), 16).unwrap_or(0);
    }
    // the first three groups are stored little-endian
    b[0..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    b
}

// ---------------------------------------------------------------------------
// Bits Microsoft Project keeps in the meta data of a task record
// ---------------------------------------------------------------------------

struct TaskBits {
    milestone: (usize, u8),
    effort_driven: (usize, u8),
    ignore_resource_calendar: (usize, u8),
    /// in the Fixed2Meta item
    manual: (usize, u8),
}

fn task_bits(app: u32) -> TaskBits {
    match app {
        0..=14 => TaskBits { milestone: (8, 0x20), effort_driven: (11, 0x10), ignore_resource_calendar: (10, 0x02), manual: (8, 0x08) },
        15 => TaskBits { milestone: (10, 0x02), effort_driven: (13, 0x08), ignore_resource_calendar: (17, 0x20), manual: (8, 0x80) },
        _ => TaskBits { milestone: (10, 0x02), effort_driven: (13, 0x08), ignore_resource_calendar: (17, 0x20), manual: (8, 0x80) },
    }
}

fn set_bit(buf: &mut [u8], (at, mask): (usize, u8), on: bool) {
    if let Some(b) = buf.get_mut(at) {
        if on {
            *b |= mask;
        } else {
            *b &= !mask;
        }
    }
}

/// Where (in the Fixed2Meta item) the bit is that makes a resource that isn't a work resource a
/// cost resource rather than a material one.
const COST_RES_BIT: (usize, u8) = (8, 0x10);

/// Where a resource's "work resource" bit is.
fn work_res_bit(app: u32) -> (usize, u8) {
    if app >= 15 {
        (12, 0x10)
    } else {
        (9, 0x02)
    }
}

// ---------------------------------------------------------------------------
// Building
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Normal,
    Summary,
    Milestone,
}

fn role_of(t: &Task) -> Role {
    if t.summary {
        Role::Summary
    } else if t.is_milestone() {
        Role::Milestone
    } else {
        Role::Normal
    }
}

/// How the template is used.
pub enum Template<'a> {
    /// The built-in empty project: everything in it but its settings is replaced.
    Seed,
    /// The .mpp file the plan was opened from (as bytes, with the plan as read from it): records of
    /// tasks, resources, assignments, links and calendars that are still in the plan start from
    /// their own record, so what PlanDeck doesn't model about them is kept.
    Original(&'a [u8], &'a Project),
    /// Another file saved by Microsoft Project used like the built-in empty project, with the
    /// plan as read from it (used to make the built-in empty project).
    Fresh(&'a [u8], &'a Project),
}

/// Why a .mpp file wasn't built.
#[derive(Debug)]
pub enum BuildError {
    /// The template can't be used as one (a file from before Project 2010, or a layout PlanDeck
    /// can't write), so nothing was built from it. Building from another template may work.
    Template(String),
    /// The file was built but couldn't be written, or doesn't read back as the plan.
    Failed(String),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildError::Template(e) | BuildError::Failed(e) => f.write_str(e),
        }
    }
}

impl From<String> for BuildError {
    fn from(e: String) -> Self {
        BuildError::Failed(e)
    }
}

impl From<BuildError> for String {
    fn from(e: BuildError) -> Self {
        e.to_string()
    }
}

/// An error that means the template can't be used.
fn unusable(e: impl Into<String>) -> BuildError {
    BuildError::Template(e.into())
}

/// Build a complete .mpp file for `p`.
pub fn build_mpp(template: Template, p: &Project) -> Result<Vec<u8>, BuildError> {
    let (bytes, base, keep) = match template {
        Template::Seed => {
            let base = crate::mpp::read_mpp_bytes(SEED.to_vec(), "Project1").map_err(unusable)?;
            (SEED.to_vec(), base, false)
        }
        Template::Original(b, base) => (b.to_vec(), base.clone(), true),
        Template::Fresh(b, base) => (b.to_vec(), base.clone(), false),
    };
    // a date the file can't hold is refused with a clear reason before anything is built
    crate::mppwrite::check_dates(p)?;
    let mut p = p.clone();
    p.normalize_levels();
    // in Project every work and material resource has a calendar of its own
    let work: Vec<u32> = p.resources.iter().filter(|r| r.kind != ResKind::Cost).map(|r| r.uid).collect();
    for uid in work {
        p.ensure_resource_calendar(uid);
    }
    let out = build(&bytes, &base, keep, &p)?;
    check(&out, &p)?;
    Ok(out)
}

fn build(bytes: &[u8], tp: &Project, keep: bool, p: &Project) -> Result<Vec<u8>, BuildError> {
    let cf = cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).map_err(|e| unusable(format!("The template isn't a readable .mpp file ({e}).")))?;
    let dir = cf
        .read_root_storage()
        .find(|e| e.is_storage() && e.name().trim() == "114")
        .map(|e| e.name().to_string())
        .ok_or_else(|| unusable("Only files in the format of Project 2010 or later can be used to save a .mpp file."))?;
    let mut f = File { cf, dir };
    let app = f.read_root("/\u{1}CompObj").and_then(|b| application_version(&b)).unwrap_or(14);
    let props_raw = f.read("Props").ok_or_else(|| unusable("The template has no project settings."))?;
    let props = parse_props(&props_raw);
    let tlay = FIELD_MAP_TASK.iter().rev().find_map(|k| props.get(k)).map(|b| Layout::parse(b, 0x0B40)).ok_or_else(|| unusable("The template has no task layout."))?;
    let rlay = FIELD_MAP_RES.iter().rev().find_map(|k| props.get(k)).map(|b| Layout::parse(b, 0x0C40)).ok_or_else(|| unusable("The template has no resource layout."))?;
    let alay = FIELD_MAP_ASSN.iter().rev().find_map(|k| props.get(k)).map(|b| Layout::parse(b, 0x0F40)).ok_or_else(|| unusable("The template has no assignment layout."))?;
    for (lay, need, what) in
        [(&tlay, [T_UID, T_ID, T_OUTLINE_LEVEL], "task"), (&rlay, [R_UID, R_ID, R_MAX_UNITS], "resource"), (&alay, [A_UID, A_TASK, A_RES], "assignment")]
    {
        if need.iter().any(|f| !lay.has(*f)) {
            return Err(unusable(format!("The template's {what} layout isn't one PlanDeck can write.")));
        }
    }
    let now = chrono::Local::now().naive_local();
    let pcal = p.calendar();

    // ---------------- assignments as the template has them ----------------
    let atab = read_table(&mut f, "TBkndAssn", &|r| alay.get_i32(r, A_UID), &|r| r.meta.first().is_some_and(|b| *b != 0)).map_err(unusable)?;
    let asg_by_key: HashMap<(i32, i32), &Rec> = atab.recs.iter().filter_map(|r| Some(((alay.get_i32(r, A_TASK)?, alay.get_i32(r, A_RES)?), r))).collect();
    let asg_proto = atab.recs.iter().find(|r| alay.get_i32(r, A_RES).is_some_and(|x| x >= 0));
    let template_asg: HashMap<(u32, u32), (f64, i64, NaiveDateTime, NaiveDateTime, u8)> =
        tp.tasks.iter().flat_map(|t| t.assignments.iter().map(move |a| ((t.uid, a.res), (a.units, a.work, t.start, t.finish, t.percent)))).collect();
    // assignments that haven't changed keep what Project worked out for them, such as costs
    // from other rate tables or rates that change over time
    let unchanged = |t: &Task, a: &Assignment| -> bool {
        keep && template_asg.get(&(t.uid, a.res)).is_some_and(|o| o.0 == a.units && o.1 == a.work && o.2 == t.start && o.3 == t.finish && o.4 == t.percent)
    };
    let f64_in = |lay: &Layout, r: &Rec, field: u16| -> Option<f64> {
        lay.get(r, field, 8).map(|b| f64::from_le_bytes(b.try_into().unwrap())).filter(|v| v.is_finite())
    };
    let kept_cost: HashMap<(u32, u32), (f64, f64)> = p
        .tasks
        .iter()
        .flat_map(|t| t.assignments.iter().map(move |a| (t, a)))
        .filter(|(t, a)| unchanged(t, a))
        .filter_map(|(t, a)| {
            let r = asg_by_key.get(&(t.uid as i32, a.res as i32))?;
            Some(((t.uid, a.res), (f64_in(&alay, r, A_COST)? / 100.0, f64_in(&alay, r, A_ACTUAL_COST)? / 100.0)))
        })
        .collect();

    // ---------------- tasks ----------------
    let ttab = read_table(&mut f, "TBkndTask", &|r| tlay.get_i32(r, T_UID), &|r| u32_at(&r.meta, 0).is_some_and(|m| m & 2 != 0)).map_err(unusable)?;
    let template_roles: HashMap<u32, Role> = tp.tasks.iter().map(|t| (t.uid, role_of(t))).collect();
    let by_uid: HashMap<i32, &Rec> = ttab.recs.iter().filter_map(|r| r.uid.map(|u| (u, r))).collect();
    let proto = |role: Role| -> Option<&Rec> {
        let pick = |want: Role| tp.tasks.iter().find(|t| role_of(t) == want).and_then(|t| by_uid.get(&(t.uid as i32)).copied());
        match role {
            Role::Normal => pick(Role::Normal).or_else(|| pick(Role::Milestone)),
            Role::Milestone => pick(Role::Milestone).or_else(|| pick(Role::Normal)),
            Role::Summary => pick(Role::Summary),
        }
    };
    let bits = task_bits(app);
    let root = by_uid.get(&0).copied().cloned().ok_or_else(|| unusable("The template has no project summary task."))?;
    let parents = p.parents();
    let wbs = p.wbs_numbers();
    // GUIDs: kept for tasks that were in the template, new otherwise
    let mut tguid: HashMap<u32, Guid> = HashMap::new();
    let guid_in = |lay: &Layout, r: &Rec, field: u16| -> Option<Guid> {
        lay.get(r, field, 16).and_then(|b| b.try_into().ok()).filter(|g: &Guid| g.iter().any(|x| *x != 0))
    };
    let root_guid = if keep { guid_in(&tlay, &root, T_GUID).unwrap_or_else(new_guid) } else { new_guid() };
    tguid.insert(0, root_guid);
    for t in &p.tasks {
        let g = if keep { by_uid.get(&(t.uid as i32)).and_then(|r| guid_in(&tlay, r, T_GUID)) } else { None };
        tguid.insert(t.uid, g.unwrap_or_else(new_guid));
    }
    // costs and work rolled up from assignments
    let res_of: HashMap<u32, &Resource> = p.resources.iter().map(|r| (r.uid, r)).collect();
    let rate_cost = |a: &Assignment| -> f64 {
        match res_of.get(&a.res) {
            Some(r) => match r.kind {
                ResKind::Work => a.work as f64 / 60.0 * r.rate + r.cost_per_use,
                ResKind::Material => a.units * r.rate + r.cost_per_use,
                ResKind::Cost => r.cost_per_use,
            },
            None => 0.0,
        }
    };
    // (cost, actual cost) of an assignment
    let asg_cost = |t: &Task, a: &Assignment| -> (f64, f64) {
        kept_cost.get(&(t.uid, a.res)).copied().unwrap_or_else(|| {
            let c = rate_cost(a);
            (c, c * t.percent.min(100) as f64 / 100.0)
        })
    };
    let asg_work = |a: &Assignment| -> f64 {
        match res_of.get(&a.res).map(|r| r.kind) {
            Some(ResKind::Work) | None => a.work.max(0) as f64,
            _ => 0.0,
        }
    };
    // leaf totals, then summaries add up their children
    let n = p.tasks.len();
    let mut work = vec![0f64; n];
    let mut cost = vec![0f64; n];
    let mut actual_work = vec![0f64; n];
    let mut actual_cost = vec![0f64; n];
    for (i, t) in p.tasks.iter().enumerate() {
        if t.summary {
            continue;
        }
        let pct = t.percent.min(100) as f64 / 100.0;
        for a in &t.assignments {
            let (c, ac) = asg_cost(t, a);
            work[i] += asg_work(a);
            cost[i] += c;
            actual_cost[i] += ac;
        }
        actual_work[i] = work[i] * pct;
    }
    for i in (0..n).rev() {
        if let Some(pi) = parents[i] {
            work[pi] += work[i];
            cost[pi] += cost[i];
            actual_work[pi] += actual_work[i];
            actual_cost[pi] += actual_cost[i];
        }
    }
    // free slack: room before the earliest successor needs the task (finish-to-start links)
    let mut free: HashMap<u32, i64> = p.tasks.iter().map(|t| (t.uid, t.slack.max(0))).collect();
    let idx: HashMap<u32, usize> = p.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
    for s in &p.tasks {
        for l in &s.preds {
            let Some(&pi) = idx.get(&l.pred) else {
                continue;
            };
            let pt = &p.tasks[pi];
            let room = match l.kind {
                LinkType::FS => p.task_calendar(pt).work_between(pt.finish, s.start) - l.lag,
                _ => 0,
            };
            let e = free.entry(pt.uid).or_insert(0);
            *e = (*e).min(room.max(0));
        }
    }

    // actual dates; a summary that has started carries its own start as the actual start (as
    // Project-saved files do), and the last actual finish once all its tasks are finished
    let mut actual: Vec<(Option<NaiveDateTime>, Option<NaiveDateTime>)> = p.tasks.iter().map(|t| (t.actual_start, t.actual_finish)).collect();
    {
        let mut kids: Vec<Vec<usize>> = vec![vec![]; n];
        for i in 0..n {
            if let Some(pi) = parents[i] {
                kids[pi].push(i);
            }
        }
        for i in (0..n).rev() {
            if p.tasks[i].summary && !kids[i].is_empty() {
                let s = kids[i].iter().filter_map(|&k| actual[k].0).min().map(|a| a.min(p.tasks[i].start));
                let f = if kids[i].iter().all(|&k| actual[k].1.is_some()) { kids[i].iter().filter_map(|&k| actual[k].1).max() } else { None };
                actual[i] = (s, f);
            }
        }
    }
    let mut out_tasks: Vec<Rec> = vec![];
    // the project summary task
    {
        let mut r = root.clone();
        let start = p.tasks.iter().map(|t| t.start).min().unwrap_or_else(|| pcal.next_start(p.start.and_hms_opt(0, 0, 0).unwrap()));
        let finish = p.tasks.iter().map(|t| t.finish).max().unwrap_or(start);
        let dur = pcal.work_between(start, finish);
        let leaf_dur: i64 = p.tasks.iter().filter(|t| !t.summary).map(|t| t.duration).sum();
        let done: i64 = p.tasks.iter().filter(|t| !t.summary).map(|t| t.duration * t.percent.min(100) as i64 / 100).sum();
        let pct = if leaf_dur > 0 { (done * 100 / leaf_dur) as u16 } else { 0 };
        let tw: f64 = p.tasks.iter().enumerate().filter(|(i, _)| parents[*i].is_none()).map(|(i, _)| work[i]).sum();
        let tc: f64 = p.tasks.iter().enumerate().filter(|(i, _)| parents[*i].is_none()).map(|(i, _)| cost[i]).sum();
        let taw: f64 = p.tasks.iter().enumerate().filter(|(i, _)| parents[*i].is_none()).map(|(i, _)| actual_work[i]).sum();
        let tac: f64 = p.tasks.iter().enumerate().filter(|(i, _)| parents[*i].is_none()).map(|(i, _)| actual_cost[i]).sum();
        tlay.put(&mut r, T_START, &ts(Some(start)));
        tlay.put(&mut r, T_EARLY_START, &ts(Some(start)));
        tlay.put(&mut r, T_LATE_START, &ts(Some(start)));
        tlay.put(&mut r, T_FINISH, &ts(Some(finish)));
        tlay.put(&mut r, T_EARLY_FINISH, &ts(Some(finish)));
        tlay.put(&mut r, T_LATE_FINISH, &ts(Some(finish)));
        tlay.put(&mut r, T_DURATION, &tenths(dur));
        tlay.put(&mut r, T_MANUAL_DURATION, &tenths(dur));
        tlay.put(&mut r, T_ACTUAL_DURATION, &tenths(dur * pct as i64 / 100));
        tlay.put(&mut r, T_REMAINING_DURATION, &tenths(dur - dur * pct as i64 / 100));
        tlay.put(&mut r, T_PERCENT, &u16b(pct));
        tlay.put(&mut r, T_PERCENT_WORK, &u16b(if tw > 0.0 { (taw * 100.0 / tw).round() as u16 } else { pct }));
        tlay.put(&mut r, T_WORK, &f64b(tw * 1000.0));
        tlay.put(&mut r, T_ACTUAL_WORK, &f64b(taw * 1000.0));
        tlay.put(&mut r, T_REMAINING_WORK, &f64b((tw - taw) * 1000.0));
        tlay.put(&mut r, T_COST, &f64b(tc * 100.0));
        tlay.put(&mut r, T_ACTUAL_COST, &f64b(tac * 100.0));
        tlay.put(&mut r, T_REMAINING_COST, &f64b((tc - tac) * 100.0));
        let first_actual = p.tasks.iter().filter_map(|t| t.actual_start).min();
        let all_done = !p.tasks.is_empty() && p.tasks.iter().all(|t| t.summary || t.actual_finish.is_some());
        tlay.put(&mut r, T_ACTUAL_START, &ts(first_actual));
        tlay.put(&mut r, T_ACTUAL_FINISH, &ts(if all_done { Some(finish) } else { None }));
        tlay.put(&mut r, T_GUID, &root_guid);
        tlay.put(&mut r, T_SEQUENCE, &f64b(1.0));
        if !keep {
            tlay.put(&mut r, T_CREATED, &ts(Some(now)));
        }
        if !keep {
            r.var.retain(|k, _| [1u16, 6, T_BASELINE_DURATION, T_BASELINE_START, T_BASELINE_FINISH, T_BASELINE_DURATION_UNITS].contains(k));
        }
        r.var.insert(T_NAME, utf16_bytes(&p.name));
        out_tasks.push(r);
    }
    for (i, t) in p.tasks.iter().enumerate() {
        let uid = t.uid as i32;
        let role = role_of(t);
        let own = if keep { by_uid.get(&uid).copied() } else { None };
        // whether the record's meta data was replaced, which takes its custom flags with it
        let mut meta_replaced = false;
        let mut r = match own {
            Some(r) => {
                let mut r = r.clone();
                // a task that became a summary (or stopped being one) takes the meta data of
                // a task of its new kind
                let was = template_roles.get(&t.uid).copied().unwrap_or(role);
                if (was == Role::Summary) != (role == Role::Summary) {
                    if let Some(pr) = proto(role) {
                        let keep_off = |dst: &mut Vec<u8>, src: &Vec<u8>| {
                            let off = dst.get(4..8).map(|s| s.to_vec());
                            *dst = src.clone();
                            if let (Some(o), true) = (off, dst.len() >= 8) {
                                dst[4..8].copy_from_slice(&o);
                            }
                        };
                        keep_off(&mut r.meta, &pr.meta);
                        keep_off(&mut r.meta2, &pr.meta2);
                        meta_replaced = true;
                    }
                }
                r
            }
            None => {
                let pr = proto(role).or_else(|| proto(Role::Normal)).ok_or_else(|| unusable("The template has no task to start new tasks from."))?;
                let mut r = pr.clone();
                // keep only the "no baseline" values a new task in Project has
                r.var.retain(|k, _| [1u16, 6, T_BASELINE_DURATION, T_BASELINE_START, T_BASELINE_FINISH, T_BASELINE_DURATION_UNITS].contains(k));
                tlay.put(&mut r, T_CREATED, &ts(Some(now)));
                r
            }
        };
        r.uid = Some(uid);
        let parent_uid = parents[i].map(|pi| p.tasks[pi].uid).unwrap_or(0);
        let cal = p.task_calendar(t);
        let dur = t.duration.max(0);
        let pct = t.percent.min(100) as i64;
        let actual_dur = if pct >= 100 { dur } else { dur * pct / 100 };
        tlay.put(&mut r, T_UID, &i32b(uid));
        tlay.put(&mut r, T_ID, &i32b(i as i32 + 1));
        tlay.put(&mut r, T_OUTLINE_LEVEL, &u16b(t.level.max(1) as u16));
        tlay.put(&mut r, T_PARENT, &i32b(parent_uid as i32));
        tlay.put(&mut r, T_GUID, &tguid[&t.uid]);
        tlay.put(&mut r, T_PARENT_GUID, &tguid.get(&parent_uid).copied().unwrap_or(root_guid));
        // the order Project lists tasks in: ID + 1
        tlay.put(&mut r, T_SEQUENCE, &f64b(i as f64 + 2.0));
        tlay.put(&mut r, T_DURATION, &tenths(dur));
        // the duration written is working time: an elapsed unit becomes its plain one
        if let Some(u) = tlay.get(&r, T_DURATION_UNITS, 2).and_then(|b| u16_at(&b, 0)).filter(|u| is_elapsed_unit(*u)) {
            tlay.put(&mut r, T_DURATION_UNITS, &u16b(u - 1));
        }
        tlay.put(&mut r, T_MANUAL_DURATION, &tenths(dur));
        tlay.put(&mut r, T_MANUAL_DURATION_UNITS, &u16b(UNIT_DAYS));
        tlay.put(&mut r, T_ACTUAL_DURATION, &tenths(actual_dur));
        tlay.put(&mut r, T_REMAINING_DURATION, &tenths(dur - actual_dur));
        tlay.put(&mut r, T_PERCENT, &u16b(pct as u16));
        let pw = if work[i] > 0.0 { (actual_work[i] * 100.0 / work[i]).round() as u16 } else { pct as u16 };
        tlay.put(&mut r, T_PERCENT_WORK, &u16b(pw));
        tlay.put(&mut r, T_START, &ts(Some(t.start)));
        if t.mode == TaskMode::Manual {
            tlay.put(&mut r, T_MANUAL_START, &ts(Some(t.start)));
        }
        tlay.put(&mut r, T_FINISH, &ts(Some(t.finish)));
        tlay.put(&mut r, T_EARLY_START, &ts(Some(t.start)));
        tlay.put(&mut r, T_EARLY_FINISH, &ts(Some(t.finish)));
        tlay.put(&mut r, T_LATE_START, &ts(Some(t.late_start)));
        tlay.put(&mut r, T_LATE_FINISH, &ts(Some(t.late_finish)));
        tlay.put(&mut r, T_ACTUAL_START, &ts(actual[i].0));
        tlay.put(&mut r, T_ACTUAL_FINISH, &ts(actual[i].1));
        let (stop, resume) = if pct > 0 && pct < 100 {
            let s = t.actual_start.map(|a| cal.add(a, actual_dur));
            (s, s)
        } else if pct >= 100 {
            (t.actual_finish.or(Some(t.finish)), None)
        } else {
            (None, None)
        };
        tlay.put(&mut r, T_STOP, &ts(stop));
        tlay.put(&mut r, T_RESUME, &ts(resume));
        tlay.put(&mut r, T_CONSTRAINT_TYPE, &u16b(t.constraint_type.to_ms() as u16));
        tlay.put(&mut r, T_CONSTRAINT_DATE, &ts(if t.constraint_type.needs_date() { t.constraint } else { None }));
        tlay.put(&mut r, T_DEADLINE, &ts(t.deadline));
        tlay.put(&mut r, T_PRIORITY, &u16b(t.priority.min(1000) as u16));
        tlay.put(&mut r, T_TYPE, &u16b(if t.summary { TaskType::FixedDuration.to_ms() } else { t.task_type.to_ms() } as u16));
        tlay.put(&mut r, T_CALENDAR, &i32b(t.calendar.filter(|c| p.calendar_by_uid(*c).is_some()).map(|c| c as i32).unwrap_or(-1)));
        tlay.put(&mut r, T_LEVELING_DELAY, &i32b(0));
        tlay.put(&mut r, T_FREE_SLACK, &tenths(free.get(&t.uid).copied().unwrap_or(0)));
        tlay.put(&mut r, T_START_SLACK, &tenths(t.slack));
        tlay.put(&mut r, T_FINISH_SLACK, &tenths(t.slack));
        tlay.put(&mut r, T_WORK, &f64b(work[i] * 1000.0));
        tlay.put(&mut r, T_ACTUAL_WORK, &f64b(actual_work[i] * 1000.0));
        tlay.put(&mut r, T_REMAINING_WORK, &f64b((work[i] - actual_work[i]) * 1000.0));
        if own.is_none() {
            tlay.put(&mut r, T_FIXED_COST, &f64b(0.0));
        }
        let fixed_cost = tlay.get(&r, T_FIXED_COST, 8).map(|b| f64::from_le_bytes(b.try_into().unwrap()) / 100.0).filter(|v| v.is_finite()).unwrap_or(0.0);
        let total_cost = cost[i] + fixed_cost;
        let act_cost = actual_cost[i] + fixed_cost * pct as f64 / 100.0;
        tlay.put(&mut r, T_COST, &f64b(total_cost * 100.0));
        tlay.put(&mut r, T_ACTUAL_COST, &f64b(act_cost * 100.0));
        tlay.put(&mut r, T_REMAINING_COST, &f64b((total_cost - act_cost) * 100.0));
        set_bit(&mut r.meta, bits.milestone, t.is_milestone() && !t.summary);
        set_bit(&mut r.meta, bits.effort_driven, t.effort_driven && !t.summary);
        set_bit(&mut r.meta, bits.ignore_resource_calendar, t.ignore_resource_calendar);
        set_bit(&mut r.meta2, bits.manual, t.mode == TaskMode::Manual);
        // variable data
        r.var.insert(T_NAME, utf16_bytes(&t.name));
        if t.notes.trim().is_empty() {
            r.var.remove(&T_NOTES);
        } else {
            let old = own.and_then(|o| o.var.get(&T_NOTES)).map(|b| crate::mpp::rtf_to_text(b));
            if old.as_deref().map(str::trim) != Some(t.notes.trim()) {
                r.var.insert(T_NOTES, text_to_rtf(&t.notes));
            }
        }
        r.var.insert(T_WBS, utf16_bytes(&wbs[i]));
        let old_baseline = tp.tasks.iter().find(|x| x.uid == t.uid).and_then(|x| x.baseline);
        if own.is_none() || old_baseline != t.baseline {
            match t.baseline {
                Some((bs, bf)) => {
                    r.var.insert(T_BASELINE_START, ts(Some(bs)));
                    r.var.insert(T_BASELINE_FINISH, ts(Some(bf)));
                    r.var.insert(T_BASELINE_DURATION, tenths(cal.work_between(bs, bf)));
                    r.var.insert(T_BASELINE_DURATION_UNITS, u16b(UNIT_DAYS));
                }
                None => {
                    r.var.insert(T_BASELINE_START, ts(None));
                    r.var.insert(T_BASELINE_FINISH, ts(None));
                }
            }
        }
        for (k, cf) in p.custom_fields.iter().enumerate() {
            if cf.field_id >> 16 != 0x0B40 {
                continue;
            }
            let field = (cf.field_id & 0xFFFF) as u16;
            let v = t.custom.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
            let old = own
                .and_then(|_| tp.tasks.iter().find(|x| x.uid == t.uid))
                .and_then(|x| tp.custom_fields.iter().position(|g| g.field_id == cf.field_id).and_then(|j| x.custom.get(j)).map(|s| s.trim().to_string()));
            let kind = cf.kind();
            if old.as_deref() == Some(v.as_str()) && !(kind == CustomKind::Flag && meta_replaced) {
                continue;
            }
            if kind == CustomKind::Flag {
                // a flag is a bit in the record's meta item
                let n = task_field_name(field).and_then(|f| f.trim_start_matches("Flag").parse::<u32>().ok()).unwrap_or(0);
                if let Some((at, mask)) = crate::mpp::flag_bit(true, app, n) {
                    let k = mask.trailing_zeros() as usize / 8;
                    set_bit(&mut r.meta, (at + k, (mask >> (8 * k)) as u8), flag_is_set(&v));
                }
                continue;
            }
            let value = crate::mppwrite::custom_to_mpp(p, kind, &v);
            let units = duration_units_field(field);
            match value {
                Some((b, u)) => {
                    r.var.insert(field, b);
                    if let Some((uf, u)) = units.zip(u) {
                        r.var.insert(uf, u16b(u));
                    }
                }
                None => {
                    r.var.remove(&field);
                    if let Some(uf) = units {
                        r.var.remove(&uf);
                    }
                }
            }
        }
        out_tasks.push(r);
    }
    write_table(&mut f, &ttab, &out_tasks, 0x0B40)?;
    // the names of the custom columns; Project shows a custom field's values under its name
    let names: Vec<(u32, String)> = p.custom_fields.iter().filter(|c| c.field_id >> 16 == 0x0B40).filter_map(|c| Some((c.field_id, stored_field_name(&c.name)?))).collect();
    if !names.is_empty() {
        let props = f.read("TBkndTask/Props");
        // (the block as it is, the block with the names), when the file has one this understands
        let block = props.as_deref().and_then(|b| {
            let old = parse_props(b).remove(&TASK_FIELD_NAMES)?;
            let new = with_field_names(&old, names.iter().map(|(id, n)| (*id, n.as_str())))?;
            Some((old, new))
        });
        match (props, block) {
            (Some(props), Some((old, new))) => {
                if new != old {
                    f.write("TBkndTask/Props", &edit_props(&props, &HashMap::from([(TASK_FIELD_NAMES, new)]), None))?;
                }
            }
            _ => {
                let list = names.iter().map(|(_, n)| format!("\"{n}\"")).collect::<Vec<_>>().join(", ");
                return Err(BuildError::Failed(format!(
                    "The original file has no place PlanDeck can write the names of the custom columns ({list}) to, so it wasn't saved. Saving as Project XML (.xml) keeps them."
                )));
            }
        }
    }

    // ---------------- calendars (uids and GUIDs are needed by resources) ----------------
    let cal_uid_at = if app >= 15 { 8 } else { 0 };
    let ctab = read_table(&mut f, "TBkndCal", &|r| i32_at(&r.data, cal_uid_at), &|_| false).map_err(unusable)?;
    let cal_fields = |r: &Rec| -> (i32, i32, i32) {
        let (a, b, c) = (i32_at(&r.data, 0).unwrap_or(-1), i32_at(&r.data, 4).unwrap_or(-1), i32_at(&r.data, 8).unwrap_or(-1));
        if app >= 15 {
            (c, a, b)
        } else {
            (a, b, c)
        }
    };
    let cal_by_uid: HashMap<i32, &Rec> = ctab.recs.iter().filter_map(|r| r.uid.map(|u| (u, r))).collect();
    let base_proto = ctab.recs.iter().find(|r| cal_fields(r).1 < 0 && cal_fields(r).0 > 0);
    let derived_proto = ctab.recs.iter().find(|r| cal_fields(r).1 > 0);

    // ---------------- resources ----------------
    let rtab = read_table(&mut f, "TBkndRsc", &|r| rlay.get_i32(r, R_UID), &|_| false).map_err(unusable)?;
    let res_by_uid: HashMap<i32, &Rec> = rtab.recs.iter().filter_map(|r| r.uid.map(|u| (u, r))).collect();
    let template_kinds: HashMap<u32, ResKind> = tp.resources.iter().map(|r| (r.uid, r.kind)).collect();
    let res_proto = |kind: ResKind| -> Option<&Rec> { tp.resources.iter().find(|r| r.kind == kind).and_then(|r| res_by_uid.get(&(r.uid as i32)).copied()) };
    let mut rguid: HashMap<u32, Guid> = HashMap::new();
    let mut out_res: Vec<Rec> = vec![];
    // resource 0 is Project's own placeholder; keep it as it is
    let res0 = res_by_uid.get(&0).copied().cloned();
    if let Some(r0) = &res0 {
        rguid.insert(0, guid_in(&rlay, r0, R_GUID).unwrap_or_else(new_guid));
        out_res.push(r0.clone());
    }
    for r in &p.resources {
        let g = if keep { res_by_uid.get(&(r.uid as i32)).and_then(|x| guid_in(&rlay, x, R_GUID)) } else { None };
        rguid.insert(r.uid, g.unwrap_or_else(new_guid));
    }
    // resource totals
    let mut rwork: HashMap<u32, (f64, f64, f64, f64, f64)> = HashMap::new(); // work, actual work, cost, actual cost, peak units
    for t in &p.tasks {
        let pct = t.percent.min(100) as f64 / 100.0;
        for a in &t.assignments {
            let e = rwork.entry(a.res).or_default();
            let (w, (c, ac)) = (asg_work(a), asg_cost(t, a));
            e.0 += w;
            e.1 += w * pct;
            e.2 += c;
            e.3 += ac;
            e.4 = e.4.max(a.units);
        }
    }
    // a resource whose assignments are all as the template had them keeps the totals Project
    // stored for it
    let mut res_dirty: HashSet<u32> = HashSet::new();
    let mut new_keys: HashSet<(u32, u32)> = HashSet::new();
    for t in &p.tasks {
        for a in &t.assignments {
            new_keys.insert((t.uid, a.res));
            if !unchanged(t, a) {
                res_dirty.insert(a.res);
            }
        }
    }
    for k in template_asg.keys().filter(|k| !new_keys.contains(k)) {
        res_dirty.insert(k.1);
    }
    let wbit = work_res_bit(app);
    for (i, r) in p.resources.iter().enumerate() {
        let uid = r.uid as i32;
        let own = if keep { res_by_uid.get(&uid).copied() } else { None };
        let mut rec = match own {
            Some(x) if template_kinds.get(&r.uid) == Some(&r.kind) => x.clone(),
            Some(x) => {
                let mut x = x.clone();
                if let Some(pr) = res_proto(r.kind) {
                    let off = x.meta.get(4..8).map(|s| s.to_vec());
                    x.meta = pr.meta.clone();
                    if let (Some(o), true) = (off, x.meta.len() >= 8) {
                        x.meta[4..8].copy_from_slice(&o);
                    }
                }
                x
            }
            None => {
                // (a cost resource, which the built-in empty project has none of, starts from a
                // material one: neither is a work resource)
                let pr = res_proto(r.kind)
                    .or_else(|| if r.kind == ResKind::Cost { res_proto(ResKind::Material) } else { None })
                    .or_else(|| res_proto(ResKind::Work))
                    .or_else(|| rtab.recs.iter().find(|x| x.uid.is_some_and(|u| u > 0)))
                    .ok_or_else(|| unusable("The template has no resource to start new resources from."))?;
                let mut x = pr.clone();
                x.var.clear();
                x
            }
        };
        if res_proto(r.kind).is_none() || (own.is_some() && template_kinds.get(&r.uid) != Some(&r.kind)) {
            set_bit(&mut rec.meta, wbit, r.kind == ResKind::Work);
            set_bit(&mut rec.meta2, COST_RES_BIT, r.kind == ResKind::Cost);
        }
        rec.uid = Some(uid);
        let (w, aw, c, ac, peak) = rwork.get(&r.uid).copied().unwrap_or_default();
        rlay.put(&mut rec, R_UID, &i32b(uid));
        rlay.put(&mut rec, R_ID, &i32b(i as i32 + 1));
        rlay.put(&mut rec, R_MAX_UNITS, &f64b(r.max_units * 10000.0));
        rlay.put(&mut rec, R_RATE, &f64b(r.rate));
        rlay.put(&mut rec, R_COST_PER_USE, &f64b(r.cost_per_use * 100.0));
        if own.is_none() || res_dirty.contains(&r.uid) {
            rlay.put(&mut rec, R_WORK, &f64b(w * 1000.0));
            rlay.put(&mut rec, R_REGULAR_WORK, &f64b(w * 1000.0));
            rlay.put(&mut rec, R_ACTUAL_WORK, &f64b(aw * 1000.0));
            rlay.put(&mut rec, R_REMAINING_WORK, &f64b((w - aw) * 1000.0));
            rlay.put(&mut rec, R_COST, &f64b(c * 100.0));
            rlay.put(&mut rec, R_ACTUAL_COST, &f64b(ac * 100.0));
            rlay.put(&mut rec, R_REMAINING_COST, &f64b((c - ac) * 100.0));
            rlay.put(&mut rec, R_PEAK, &f64b(peak * 10000.0));
        }
        rlay.put(&mut rec, R_GUID, &rguid[&r.uid]);
        rlay.put(&mut rec, R_CALENDAR_GUID, &rguid[&r.uid]);
        rlay.put(&mut rec, R_SEQUENCE, &f64b(i as f64 + 2.0));
        for (field, v) in [(R_NAME, &r.name), (R_INITIALS, &r.initials), (R_GROUP, &r.group)] {
            if v.is_empty() {
                rec.var.remove(&field);
            } else {
                rec.var.insert(field, utf16_bytes(v));
            }
        }
        out_res.push(rec);
    }
    write_table(&mut f, &rtab, &out_res, 0x0C40)?;

    // ---------------- calendars ----------------
    let mut cguid: HashMap<u32, Guid> = HashMap::new();
    for c in &p.calendars {
        let g = if keep {
            cal_by_uid.get(&(c.uid as i32)).and_then(|r| r.data2.get(0..16)).and_then(|b| b.try_into().ok()).filter(|g: &Guid| g.iter().any(|x| *x != 0))
        } else {
            None
        };
        cguid.insert(c.uid, g.unwrap_or_else(new_guid));
    }
    let owner: HashMap<u32, u32> = p.resources.iter().filter_map(|r| r.calendar.map(|c| (c, r.uid))).collect();
    let mut out_cal: Vec<Rec> = vec![];
    let mut used_cal_uids: HashSet<i32> = p.calendars.iter().map(|c| c.uid as i32).collect();
    // the placeholder resource's calendar stays as it is
    if res0.is_some() {
        if let Some(r0c) = ctab.recs.iter().find(|r| cal_fields(r).2 == 0 && cal_fields(r).1 > 0) {
            let mut r = r0c.clone();
            let (uid, base, _) = cal_fields(&r);
            let mut uid = uid;
            if used_cal_uids.contains(&uid) {
                uid = used_cal_uids.iter().max().copied().unwrap_or(0) + 1;
            }
            used_cal_uids.insert(uid);
            let base = if p.calendars.iter().any(|c| c.uid as i32 == base && c.is_base()) { base } else { p.calendar_uid as i32 };
            let fields = if app >= 15 { [base, 0, uid] } else { [uid, base, 0] };
            for (k, v) in fields.iter().enumerate() {
                if r.data.len() >= k * 4 + 4 {
                    r.data[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            if r.data2.len() >= 48 {
                let bg = cguid.get(&(base as u32)).copied().unwrap_or([0; 16]);
                r.data2[32..48].copy_from_slice(&bg);
            }
            r.uid = Some(uid);
            out_cal.push(r);
        }
    }
    let mut base_ordinal = 0u8;
    for c in &p.calendars {
        let uid = c.uid as i32;
        let derived = c.base.is_some_and(|b| p.calendar_by_uid(b).is_some_and(|x| x.is_base()));
        let res = owner.get(&c.uid).copied();
        let own = if keep { cal_by_uid.get(&uid).copied() } else { None };
        let mut r = match own {
            Some(x) if (cal_fields(x).1 > 0) == derived => x.clone(),
            _ => {
                let pr = if derived { derived_proto.or(base_proto) } else { base_proto.or(derived_proto) };
                let mut x = pr.ok_or_else(|| unusable("The template has no calendar to start new calendars from."))?.clone();
                x.var.clear();
                x
            }
        };
        if !derived {
            base_ordinal = base_ordinal.saturating_add(1);
            if own.is_none() && r.meta.len() >= 10 {
                r.meta[2] = base_ordinal;
                r.meta[9] = base_ordinal - 1;
            }
        }
        r.uid = Some(uid);
        let base = if derived { c.base.unwrap() as i32 } else { -1 };
        let resv = if derived { res.map(|x| x as i32).unwrap_or(-1) } else { -1 };
        let fields = if app >= 15 { [base, resv, uid] } else { [uid, base, resv] };
        if r.data.len() < 12 {
            r.data.resize(12, 0);
        }
        for (k, v) in fields.iter().enumerate() {
            r.data[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        if r.data2.len() < 48 {
            r.data2.resize(48, 0);
        }
        let g = match (derived, res) {
            (true, Some(ru)) => rguid.get(&ru).copied().unwrap_or(cguid[&c.uid]),
            _ => cguid[&c.uid],
        };
        r.data2[0..16].copy_from_slice(&g);
        let (g2, g3) = if derived { (g, cguid.get(&(base as u32)).copied().unwrap_or([0; 16])) } else { ([0; 16], [0; 16]) };
        r.data2[16..32].copy_from_slice(&g2);
        r.data2[32..48].copy_from_slice(&g3);
        if derived && res.is_some() {
            r.var.remove(&C_NAME);
        } else {
            r.var.insert(C_NAME, utf16_bytes(&c.name));
        }
        r.var.insert(C_DATA, calendar_data(c, derived));
        out_cal.push(r);
    }
    write_table(&mut f, &ctab, &out_cal, 0x0D40)?;

    // ---------------- assignments ----------------
    let mut next_asg_uid = if keep { atab.recs.iter().filter_map(|r| r.uid).max().unwrap_or(0).max(0) + 1 } else { 1 };
    let mut used_asg: HashSet<i32> = HashSet::new();
    let mut out_asg: Vec<Rec> = vec![];
    for t in &p.tasks {
        for a in &t.assignments {
            if !res_of.contains_key(&a.res) {
                continue;
            }
            let key = (t.uid as i32, a.res as i32);
            let own = if keep { asg_by_key.get(&key).copied() } else { None };
            let same = own.is_some() && unchanged(t, a);
            let mut r = match own {
                Some(x) => {
                    let mut x = x.clone();
                    // timephased data no longer fits when the assignment changed
                    if !same {
                        x.var.clear();
                    }
                    x
                }
                None => {
                    let mut x = asg_proto.ok_or_else(|| unusable("The template has no assignment to start new assignments from."))?.clone();
                    x.var.clear();
                    alay.put(&mut x, A_CREATED, &ts(Some(now)));
                    x
                }
            };
            let uid = match own.and_then(|x| x.uid) {
                Some(u) if !used_asg.contains(&u) => u,
                _ => {
                    let u = next_asg_uid;
                    next_asg_uid += 1;
                    u
                }
            };
            used_asg.insert(uid);
            r.uid = Some(uid);
            let kind = res_of.get(&a.res).map(|x| x.kind).unwrap_or(ResKind::Work);
            let w = asg_work(a);
            let pct = t.percent.min(100) as f64 / 100.0;
            let (c, ac) = asg_cost(t, a);
            alay.put(&mut r, A_UID, &i32b(uid));
            alay.put(&mut r, A_TASK, &i32b(t.uid as i32));
            alay.put(&mut r, A_RES, &i32b(a.res as i32));
            if !same {
                alay.put(&mut r, A_UNITS, &f64b(a.units * 10000.0));
                alay.put(&mut r, A_WORK, &f64b(if kind == ResKind::Material { a.units * 1000.0 * 60.0 } else { w * 1000.0 }));
                alay.put(&mut r, A_REGULAR_WORK, &f64b(w * 1000.0));
                alay.put(&mut r, A_ACTUAL_WORK, &f64b(w * pct * 1000.0));
                alay.put(&mut r, A_REMAINING_WORK, &f64b(w * (1.0 - pct) * 1000.0));
                alay.put(&mut r, A_COST, &f64b(c * 100.0));
                alay.put(&mut r, A_ACTUAL_COST, &f64b(ac * 100.0));
                alay.put(&mut r, A_REMAINING_COST, &f64b((c - ac) * 100.0));
                alay.put(&mut r, A_START, &ts(Some(t.start)));
                alay.put(&mut r, A_FINISH, &ts(Some(t.finish)));
                alay.put(&mut r, A_ACTUAL_START, &ts(t.actual_start));
                alay.put(&mut r, A_ACTUAL_FINISH, &ts(t.actual_finish));
                alay.put(&mut r, A_PERCENT_WORK, &u16b(t.percent.min(100) as u16));
                alay.put(&mut r, A_DELAY, &i32b(0));
                // Project keeps how the work is spread over time with each assignment; a flat
                // spread over the task's working time is what it gives a new assignment
                let cal = p.task_calendar(t);
                let elapsed = cal.work_between(t.start, t.finish).max(0);
                let done = if t.percent >= 100 { elapsed } else { elapsed * t.percent as i64 / 100 };
                let per_day = if kind == ResKind::Work { a.units * p.minutes_per_day as f64 / 60.0 } else { 0.0 };
                r.var.insert(A_TIMEPHASED_REMAINING, timephased_remaining(w * (1.0 - pct), per_day, elapsed - done));
                if w * pct > 0.0 {
                    r.var.insert(A_TIMEPHASED_ACTUAL, timephased_actual(w * pct, a.units, done));
                }
                if !alay.has(A_CREATED) {
                    r.var.insert(A_CREATED, ts(Some(now)));
                }
            }
            alay.put(&mut r, A_GUID, &own.and_then(|x| guid_in(&alay, x, A_GUID)).unwrap_or_else(new_guid));
            alay.put(&mut r, A_TASK_GUID, &tguid[&t.uid]);
            alay.put(&mut r, A_RES_GUID, &rguid[&a.res]);
            out_asg.push(r);
        }
    }
    write_table(&mut f, &atab, &out_asg, 0x0F40)?;

    // ---------------- links ----------------
    let ltab = read_table(&mut f, "TBkndCons", &|r| i32_at(&r.data, 0), &|_| false).map_err(unusable)?;
    let is_unit = |u: u16| (3..=12).contains(&u) || u == 19 || u == 20;
    let (mut old_votes, mut new_votes) = (0, 0);
    for r in ltab.recs.iter().filter(|r| r.data.len() >= 20) {
        let (a, b) = (u16_at(&r.data, 14).unwrap_or(0), u16_at(&r.data, 18).unwrap_or(0));
        if is_unit(a) && (b == 0 || b == 0xFFFF) {
            old_votes += 1;
        }
        if is_unit(b) {
            new_votes += 1;
        }
    }
    let new_layout = if old_votes + new_votes > 0 { new_votes > old_votes } else { app >= 15 };
    let link_by_key: HashMap<(i32, i32), &Rec> = ltab.recs.iter().filter_map(|r| Some(((i32_at(&r.data, 4)?, i32_at(&r.data, 8)?), r))).collect();
    let link_proto = ltab.recs.iter().find(|r| r.data.len() >= 20).cloned().or_else(|| {
        // a template without links: a record of the documented shape
        Some(Rec {
            meta: vec![0, 0, 0, 0, 0, 0, 0, 0, 0xF9, 0],
            data: vec![0; 20],
            meta2: vec![0, 0, 0, 0, 0, 0, 0, 0, 7],
            data2: vec![0; 48],
            var: BTreeMap::new(),
            uid: None,
        })
    });
    let mut next_link_uid = if keep { ltab.recs.iter().filter_map(|r| r.uid).max().unwrap_or(0).max(0) + 1 } else { 1 };
    let mut used_link: HashSet<i32> = HashSet::new();
    let mut out_links: Vec<Rec> = vec![];
    for t in &p.tasks {
        for l in &t.preds {
            if !idx.contains_key(&l.pred) {
                continue;
            }
            let key = (l.pred as i32, t.uid as i32);
            let own = if keep { link_by_key.get(&key).copied() } else { None };
            let mut r = own.cloned().or_else(|| link_proto.clone()).unwrap();
            let uid = match own.and_then(|x| x.uid) {
                Some(u) if !used_link.contains(&u) => u,
                _ => {
                    let u = next_link_uid;
                    next_link_uid += 1;
                    u
                }
            };
            used_link.insert(uid);
            r.uid = Some(uid);
            if r.data.len() < 20 {
                r.data.resize(20, 0);
            }
            r.data[0..4].copy_from_slice(&uid.to_le_bytes());
            r.data[4..8].copy_from_slice(&(l.pred as i32).to_le_bytes());
            r.data[8..12].copy_from_slice(&(t.uid as i32).to_le_bytes());
            r.data[12..14].copy_from_slice(&(l.kind.to_ms() as u16).to_le_bytes());
            let units = if l.lag % p.minutes_per_day.max(1) == 0 { UNIT_DAYS } else { UNIT_HOURS };
            let lag = min_to_tenths(l.lag).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            if new_layout {
                r.data[14..18].copy_from_slice(&lag.to_le_bytes());
                r.data[18..20].copy_from_slice(&units.to_le_bytes());
            } else {
                r.data[14..16].copy_from_slice(&units.to_le_bytes());
                r.data[16..20].copy_from_slice(&lag.to_le_bytes());
            }
            if r.data2.len() < 48 {
                r.data2.resize(48, 0);
            }
            let lg = own.and_then(|x| x.data2.get(0..16)).and_then(|b| <Guid>::try_from(b).ok()).filter(|g| g.iter().any(|x| *x != 0)).unwrap_or_else(new_guid);
            r.data2[0..16].copy_from_slice(&lg);
            r.data2[16..32].copy_from_slice(&tguid[&l.pred]);
            r.data2[32..48].copy_from_slice(&tguid[&t.uid]);
            out_links.push(r);
        }
    }
    write_table(&mut f, &ltab, &out_links, 0x0E40)?;

    // ---------------- project settings ----------------
    // the project's start date (tasks with progress or constraints can lie before it)
    let project_start = pcal.next_start(p.start.and_hms_opt(0, 0, 0).unwrap());
    let project_finish = p.tasks.iter().map(|t| t.finish).max().unwrap_or(project_start).max(project_start);
    let cal_name = p.calendar_by_uid(p.calendar_uid).map(|c| c.name.clone()).unwrap_or_else(|| "Standard".into());
    let mut changes: HashMap<u32, Vec<u8>> = HashMap::new();
    changes.insert(P_START, ts(Some(project_start)));
    changes.insert(P_FINISH, ts(Some(project_finish)));
    changes.insert(P_CALENDAR_NAME, prop_text(&cal_name));
    changes.insert(P_MINUTES_PER_DAY, i32b(p.minutes_per_day as i32));
    changes.insert(P_MINUTES_PER_WEEK, i32b(p.minutes_per_week as i32));
    changes.insert(P_DAYS_PER_MONTH, u16b(p.days_per_month as u16));
    changes.insert(P_CURRENCY_SYMBOL, prop_text(&p.currency));
    changes.insert(P_STATUS_DATE, ts(p.status_date.and_then(|d| d.and_hms_opt(17, 0, 0))));
    changes.insert(P_MANAGER, prop_text(&p.manager));
    changes.insert(P_TITLE, prop_text(&p.name));
    if !keep {
        changes.insert(P_AUTHOR, prop_text(""));
        changes.insert(P_COMPANY, prop_text(""));
        changes.insert(P_GUID, new_guid().to_vec());
    }
    if !keep {
        if let Some(code) = currency_code(&p.currency) {
            changes.insert(P_CURRENCY_CODE, prop_text(code));
        }
    }
    let props_new = edit_props(&props_raw, &changes, None);
    f.write("Props", &props_new)?;
    if !keep {
        // the file's own record of where it was saved and by whom
        if let Some(b) = f.read_root("/Props14") {
            let entries = parse_props(&b);
            let mut ch = HashMap::new();
            if entries.contains_key(&P14_PATH) {
                ch.insert(P14_PATH, prop_text(&p.name));
            }
            // find the trailer after the entries to replace the name in it
            let edited = edit_props(&b, &ch, None);
            let end = u32_at(&edited, 0).map(|v| v as usize + 4).unwrap_or(edited.len());
            let trailer = edited.get(end..).filter(|t| t.len() >= 12).map(|t| saved_by_trailer(t, &p.manager));
            let edited = edit_props(&b, &ch, trailer.as_deref());
            f.write_root("/Props14", &edited)?;
        }
    }

    if !keep {
        // document properties: the template's are replaced
        let si = property_set(
            guid_from_str("F29F85E0-4FF9-1068-AB91-08002B27B3D9"),
            &[
                (1, PropValue::I2(1252)),
                (2, PropValue::Text(p.name.clone())),
                (4, PropValue::Text(p.manager.clone())),
                (18, PropValue::Text("Microsoft Project".into())),
            ],
        );
        f.write_root("/\u{5}SummaryInformation", &si)?;
        let dsi = property_set(guid_from_str("D5CDD502-2E9C-101B-9397-08002B2CF9AE"), &[(1, PropValue::I2(1252))]);
        f.write_root("/\u{5}DocumentSummaryInformation", &dsi)?;
    }

    f.cf.flush().map_err(|e| format!("Couldn't write the .mpp file: {e}"))?;
    Ok(f.cf.into_inner().into_inner())
}

/// Timephased remaining work spread evenly: Project's one-period form (a block count of 0 and
/// a summary block). `work` in minutes, `per_day` hours a day, `elapsed` working minutes.
fn timephased_remaining(work: f64, per_day: f64, elapsed: i64) -> Vec<u8> {
    let mut b = vec![0u8; 72];
    b[2..4].copy_from_slice(&0x20u16.to_le_bytes());
    b[4..6].copy_from_slice(&0x2Cu16.to_le_bytes());
    b[8..16].copy_from_slice(&(per_day * 20000.0).to_le_bytes());
    b[16..24].copy_from_slice(&(work * 1000.0).to_le_bytes());
    b[24..28].copy_from_slice(&((elapsed * 80).clamp(0, u32::MAX as i64) as u32).to_le_bytes());
    b[32..36].copy_from_slice(&1u32.to_le_bytes());
    b
}

/// Timephased actual work done evenly: one period. `work` in minutes, `units` the work per hour,
/// `elapsed` working minutes.
fn timephased_actual(work: f64, units: f64, elapsed: i64) -> Vec<u8> {
    let el = ((elapsed * 80).clamp(0, u32::MAX as i64) as u32).to_le_bytes();
    let mut b = vec![0u8; 76];
    b[0..2].copy_from_slice(&1u16.to_le_bytes());
    b[2..4].copy_from_slice(&0x18u16.to_le_bytes());
    b[4..6].copy_from_slice(&0x24u16.to_le_bytes());
    b[8..16].copy_from_slice(&(units * 10000.0).to_le_bytes());
    b[16..24].copy_from_slice(&(work * 1000.0).to_le_bytes());
    b[24..28].copy_from_slice(&el);
    for at in [36usize, 56] {
        b[at..at + 8].copy_from_slice(&(work * 1000.0).to_le_bytes());
        b[at + 8..at + 16].copy_from_slice(&(units * 10000.0).to_le_bytes());
        b[at + 16..at + 20].copy_from_slice(&el);
    }
    b
}

/// Calendar data: the work week (Sunday first, 60 bytes a day), then the exceptions.
fn calendar_data(c: &WorkCalendar, derived: bool) -> Vec<u8> {
    let mut d = vec![0u8; 420];
    let block = |d: &mut [u8], at: usize, periods: Option<&Periods>| match periods {
        None => {
            d[at..at + 2].copy_from_slice(&1u16.to_le_bytes());
        }
        Some(ps) => {
            let ps: Vec<&(u16, u16)> = ps.iter().take(5).collect();
            d[at + 2..at + 4].copy_from_slice(&(ps.len() as u16).to_le_bytes());
            let mut total = 0u32;
            for (k, (s, e)) in ps.iter().enumerate() {
                let len = (*e as u32).saturating_sub(*s as u32) * 10;
                total += len;
                d[at + 8 + 2 * k..at + 10 + 2 * k].copy_from_slice(&(*s * 10).to_le_bytes());
                d[at + 20 + 4 * k..at + 24 + 4 * k].copy_from_slice(&len.to_le_bytes());
                d[at + 40 + 4 * k..at + 44 + 4 * k].copy_from_slice(&total.to_le_bytes());
            }
            d[at + 4..at + 8].copy_from_slice(&total.to_le_bytes());
        }
    };
    for (k, w) in c.week.iter().enumerate() {
        let w = match w {
            Some(ps) => Some(ps),
            None if derived => None,
            None => None,
        };
        block(&mut d, k * 60, w);
    }
    let mut ex: Vec<&crate::calendar::CalException> = c.exceptions.iter().collect();
    ex.sort_by_key(|e| e.from);
    d.extend((ex.len() as u16).to_le_bytes());
    d.extend([0, 0]);
    for (k, e) in ex.iter().enumerate() {
        let mut b = vec![0u8; 92];
        b[0..2].copy_from_slice(&day_number(e.from).to_le_bytes());
        b[2..4].copy_from_slice(&day_number(e.to).to_le_bytes());
        let days = (e.to - e.from).num_days() + 1;
        b[4..6].copy_from_slice(&(days.clamp(1, 65535) as u16).to_le_bytes());
        // the day's working time, laid out like a day of the work week at 12
        let mut day = vec![0u8; 60];
        block(&mut day, 0, Some(&e.periods));
        b[12..72].copy_from_slice(&day);
        b[72..74].copy_from_slice(&1u16.to_le_bytes()); // every day
        b[80..84].copy_from_slice(&(k as u32 + 1).to_le_bytes());
        let name: Vec<u8> = utf16_bytes(&e.name);
        b[88..92].copy_from_slice(&(name.len() as u32).to_le_bytes());
        d.extend(b);
        let mut name = name;
        while name.len() % 4 != 0 {
            name.push(0);
        }
        d.extend(name);
    }
    d.extend([0, 0, 0, 0]); // no extra work weeks
    d
}

/// TBkndTask/Props: the names given to custom task fields.
const TASK_FIELD_NAMES: u32 = 0x0440_0001;

/// A custom column's name as a .mpp file keeps it: trimmed, and no longer than the reader accepts.
/// None for a column without a name.
fn stored_field_name(name: &str) -> Option<String> {
    let name: String = name.trim().chars().take(MAX_FIELD_NAME_CHARS).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_string())
}

/// The block of custom field names with `names` given to their fields (the block as it was when
/// nothing changes), or None when the block isn't one this understands. The block starts with its
/// length less four bytes (twice) and a count of (field id, offset of the name from byte 4)
/// entries, then the names, each ending with a zero; what follows it is kept as it is.
fn with_field_names<'a>(old: &[u8], names: impl Iterator<Item = (u32, &'a str)>) -> Option<Vec<u8>> {
    let len = u32_at(old, 4)? as usize;
    let end = (4 + len).min(old.len());
    let count = u32_at(old, 8)? as usize;
    let ends = text_ends(old, end);
    let mut fields: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut total = 0usize;
    for k in 0..count {
        let (id, off) = (u32_at(old, 12 + k * 8)?, u32_at(old, 16 + k * 8)? as usize);
        let start = off.checked_add(4)?;
        let stop = ends.get(start).map_or(start, |&e| e as usize);
        // the names of a sound block don't overlap, so they fit in it
        total += stop.saturating_sub(start);
        if total > end {
            return None;
        }
        fields.insert(id, old.get(start..stop)?.to_vec());
    }
    let before = fields.clone();
    for (id, name) in names {
        fields.insert(id, name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect());
    }
    if fields == before {
        return Some(old.to_vec());
    }
    let first = 8 + 8 * fields.len();
    let mut head = vec![];
    let mut text = vec![];
    for (id, name) in &fields {
        head.extend(id.to_le_bytes());
        head.extend(((first + text.len()) as u32).to_le_bytes());
        text.extend(name);
        text.extend([0, 0]);
    }
    let len = (first + text.len()) as u32;
    let mut out = vec![];
    out.extend(len.to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend((fields.len() as u32).to_le_bytes());
    out.extend(head);
    out.extend(text);
    out.extend(&old[end..]);
    Some(out)
}

/// Read the built file back and make sure it holds the plan.
fn check(bytes: &[u8], p: &Project) -> Result<(), String> {
    let back = crate::mpp::read_mpp_bytes(bytes.to_vec(), &p.name).map_err(|e| format!("The new file didn't read back ({e}), so it wasn't saved."))?;
    let mut problems = vec![];
    if back.tasks.len() != p.tasks.len() {
        problems.push(format!("{} tasks instead of {}", back.tasks.len(), p.tasks.len()));
    } else {
        for (x, y) in back.tasks.iter().zip(&p.tasks) {
            let links = |t: &Task| {
                let mut v: Vec<(u32, i64, i64)> = t.preds.iter().map(|l| (l.pred, l.kind.to_ms(), l.lag)).collect();
                v.sort();
                v
            };
            let asg = |t: &Task| {
                let mut v: Vec<(u32, i64, i64)> = t.assignments.iter().map(|a| (a.res, (a.units * 1000.0).round() as i64, a.work)).collect();
                v.sort();
                v
            };
            let mut what = vec![];
            if x.uid != y.uid {
                what.push("unique id");
            }
            if x.name != y.name {
                what.push("name");
            }
            if x.level != y.level {
                what.push("outline level");
            }
            if x.duration != y.duration {
                what.push("duration");
            }
            if x.percent != y.percent {
                what.push("% complete");
            }
            if x.constraint_type != y.constraint_type || (y.constraint_type.needs_date() && x.constraint != y.constraint) {
                what.push("constraint");
            }
            if x.deadline != y.deadline {
                what.push("deadline");
            }
            if x.priority != y.priority {
                what.push("priority");
            }
            if !y.summary && (x.actual_start != y.actual_start || x.actual_finish != y.actual_finish) {
                what.push("actual dates");
            }
            if links(x) != links(y) {
                what.push("links");
            }
            if asg(x) != asg(y) {
                what.push("assignments");
            }
            if !y.summary && x.is_milestone() != y.is_milestone() {
                what.push("milestone");
            }
            if x.notes.trim() != y.notes.trim() {
                what.push("notes");
            }
            if !what.is_empty() {
                problems.push(format!("task {} ({})", y.name, what.join(", ")));
            }
        }
    }
    if back.resources.len() != p.resources.len()
        || back
            .resources
            .iter()
            .zip(&p.resources)
            .any(|(x, y)| x.uid != y.uid || x.name != y.name || x.kind != y.kind || (x.rate - y.rate).abs() > 1e-6 || (x.max_units - y.max_units).abs() > 1e-6)
    {
        problems.push("resources".into());
    }
    let cal_sig = |q: &Project| {
        let mut v: Vec<(String, Option<u32>, Vec<Option<Periods>>, Vec<(NaiveDate, NaiveDate, Periods)>)> = q
            .calendars
            .iter()
            .map(|c| (c.name.clone(), c.base, c.week.to_vec(), c.exceptions.iter().map(|e| (e.from, e.to, e.periods.clone())).collect()))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    if cal_sig(&back) != cal_sig(p) {
        problems.push("calendars".into());
    }
    // custom columns with a value somewhere, and their values (columns without any aren't kept)
    let columns = |q: &Project| {
        let mut v: Vec<(u32, String, Vec<String>)> = q
            .custom_fields
            .iter()
            .enumerate()
            .filter(|(_, c)| c.field_id >> 16 == 0x0B40)
            .map(|(k, c)| {
                let value = |t: &Task| {
                    let s = t.custom.get(k).map(|s| s.trim()).unwrap_or("");
                    match s.trim_end_matches('%').replace(',', ".").parse::<f64>() {
                        Ok(x) if c.numeric => fmt_custom_number(x),
                        _ => s.to_string(),
                    }
                };
                (c.field_id, stored_field_name(&c.name).unwrap_or_default(), q.tasks.iter().map(value).collect::<Vec<_>>())
            })
            .filter(|(_, _, vals)| vals.iter().any(|s| !s.is_empty()))
            .collect();
        v.sort();
        v
    };
    if columns(&back) != columns(p) {
        problems.push("custom columns".into());
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("The new file didn't read back the same as the plan ({}), so it wasn't saved.", problems.join("; ")))
    }
}

/// Make the built-in empty project from Microsoft Project's own sample files (a development
/// step; the result is `assets/new-project.mpp`). `base` gives everything but a summary task,
/// which is taken from `donor`. Both must be saved by the same version of Project.
pub fn make_seed(base: &[u8], donor: &[u8]) -> Result<Vec<u8>, String> {
    let dp = crate::mpp::read_mpp_bytes(donor.to_vec(), "donor")?;
    let summary_uid = dp.tasks.iter().find(|t| t.summary).map(|t| t.uid as i32).ok_or("The donor file has no summary task.")?;
    let open = |b: &[u8]| -> Result<(File, Layout), String> {
        let cf = cfb::CompoundFile::open(Cursor::new(b.to_vec())).map_err(|e| e.to_string())?;
        let dir = cf.read_root_storage().find(|e| e.is_storage() && e.name().trim() == "114").map(|e| e.name().to_string()).ok_or("not a Project 2010 file")?;
        let mut f = File { cf, dir };
        let props = parse_props(&f.read("Props").unwrap_or_default());
        let lay = FIELD_MAP_TASK.iter().rev().find_map(|k| props.get(k)).map(|b| Layout::parse(b, 0x0B40)).ok_or("no task layout")?;
        Ok((f, lay))
    };
    let (mut df, dlay) = open(donor)?;
    let dt = read_table(&mut df, "TBkndTask", &|r| dlay.get_i32(r, T_UID), &|r| u32_at(&r.meta, 0).is_some_and(|m| m & 2 != 0))?;
    let mut sum = dt.recs.iter().find(|r| r.uid == Some(summary_uid)).cloned().ok_or("The donor's summary task wasn't found.")?;
    let (mut bf, blay) = open(base)?;
    let bt = read_table(&mut bf, "TBkndTask", &|r| blay.get_i32(r, T_UID), &|r| u32_at(&r.meta, 0).is_some_and(|m| m & 2 != 0))?;
    let uid = bt.recs.iter().filter_map(|r| r.uid).max().unwrap_or(0) + 1;
    sum.uid = Some(uid);
    sum.var.retain(|k, _| [1u16, 6, T_BASELINE_DURATION, T_BASELINE_START, T_BASELINE_FINISH, T_BASELINE_DURATION_UNITS].contains(k));
    sum.var.insert(T_NAME, utf16_bytes("Summary"));
    blay.put(&mut sum, T_UID, &i32b(uid));
    blay.put(&mut sum, T_ID, &i32b(bt.recs.len() as i32));
    blay.put(&mut sum, T_OUTLINE_LEVEL, &u16b(1));
    blay.put(&mut sum, T_PARENT, &i32b(0));
    let mut recs = bt.recs.clone();
    recs.push(sum);
    write_table(&mut bf, &bt, &recs, 0x0B40)?;
    bf.cf.flush().map_err(|e| e.to_string())?;
    let merged = bf.cf.into_inner().into_inner();
    let mut tp = crate::mpp::read_mpp_bytes(merged.clone(), "seed")?;
    for t in tp.tasks.iter_mut() {
        t.summary = t.uid as i32 == uid;
    }
    if !tp.tasks.iter().any(|t| t.summary) {
        return Err("The summary task didn't carry over.".into());
    }
    build_mpp(Template::Fresh(&merged, &tp), &seed_project()).map_err(String::from)
}

/// The plan the built-in empty project holds: one record of each kind for new records to start
/// from.
fn seed_project() -> Project {
    let start = NaiveDate::from_ymd_opt(2025, 1, 6).unwrap();
    let mut p = Project::new_blank(start);
    p.name = "Project1".into();
    p.manager = String::new();
    let mut s = Task::new(1, "Summary", 0);
    s.level = 1;
    let mut t = Task::new(2, "Task", p.minutes_per_day);
    t.level = 2;
    let mut m = Task::new(3, "Milestone", 0);
    m.level = 2;
    m.milestone = true;
    m.preds.push(Link { pred: 2, kind: LinkType::FS, lag: 0 });
    let mut w = Resource::new(1, "Work");
    w.kind = ResKind::Work;
    let mut mat = Resource::new(2, "Material");
    mat.kind = ResKind::Material;
    p.resources = vec![w, mat];
    p.next_res_uid = 3;
    t.assignments.push(Assignment::new(1, 1.0, p.minutes_per_day));
    p.tasks = vec![s, t, m];
    p.next_uid = 4;
    p.ensure_resource_calendar(1);
    p.after_load();
    p.schedule();
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpp::read_mpp_bytes;

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, 2).unwrap()
    }

    #[test]
    fn new_project_reads_back() {
        let p = Project::sample(day());
        // build_mpp reads the file back and compares it with the plan before returning it
        let out = build_mpp(Template::Seed, &p).unwrap();
        let q = read_mpp_bytes(out, "new").unwrap();
        assert_eq!(q.tasks.len(), p.tasks.len());
        assert_eq!(q.resources.len(), p.resources.len());
        for (a, b) in q.tasks.iter().zip(&p.tasks) {
            assert_eq!((a.uid, &a.name, a.level), (b.uid, &b.name, b.level));
            assert_eq!((a.start, a.finish), (b.start, b.finish), "{}", b.name);
            assert_eq!(a.preds.len(), b.preds.len(), "{}", b.name);
        }
    }

    #[test]
    fn edited_file_keeps_untouched_records() {
        let p = Project::sample(day());
        let first = build_mpp(Template::Seed, &p).unwrap();
        let tp = read_mpp_bytes(first.clone(), "first").unwrap();
        let mut q = tp.clone();
        let uid = q.alloc_uid();
        let mut t = Task::new(uid, "Added", q.minutes_per_day);
        t.level = q.tasks.last().unwrap().level;
        q.tasks.push(t);
        let gone = q.tasks.iter().position(|t| !t.summary).unwrap();
        q.delete_rows(&[gone]);
        q.normalize_levels();
        q.schedule();
        let out = build_mpp(Template::Original(&first, &tp), &q).unwrap();
        let r = read_mpp_bytes(out, "second").unwrap();
        assert_eq!(r.tasks.len(), q.tasks.len());
        assert_eq!(r.tasks.last().unwrap().name, "Added");
        assert!(r.tasks.iter().all(|t| t.uid != tp.tasks[gone].uid));
    }

    /// Custom costs, dates, durations and flags are kept in their own forms, and a manually
    /// scheduled task keeps the dates it was given, in a new file, when values change in place
    /// and when the file is rebuilt.
    #[test]
    fn typed_custom_fields_and_manual_tasks_read_back() {
        let mut p = Project::sample(day());
        let col = |name: &str| {
            let id = task_field_id(name).unwrap();
            CustomField { name: format!("My {name}"), field: name.into(), field_id: 0x0B40_0000 + id as u32, numeric: matches!(CustomKind::of_field(name), Some(CustomKind::Number | CustomKind::Cost)) }
        };
        p.custom_fields = ["Cost4", "Date2", "Finish6", "Duration8", "Flag1", "Flag15", "Number7", "Text12"].into_iter().map(col).collect();
        let row = p.tasks.iter().position(|t| !t.summary).unwrap();
        let typed = ["1,250.75", "2026-04-01 10:15", "3 Apr 2026", "1.5 days", "yes", "Yes", "42.5", "Hello"];
        for (k, v) in typed.iter().enumerate() {
            let v = p.custom_input(k, v).unwrap();
            p.set_custom_value(row, k, v);
        }
        p.tasks[row].mode = TaskMode::Manual;
        p.schedule();
        let (start, finish) = (p.tasks[row].start, p.tasks[row].finish);
        // by column, in the plan's order (a file may keep them in another order, and leaves out
        // a column without values)
        let names: Vec<String> = p.custom_fields.iter().map(|c| c.name.clone()).collect();
        let values = |q: &Project| names.iter().map(|n| q.custom_fields.iter().position(|c| &c.name == n).map_or(String::new(), |k| q.custom_value(row, k).to_string())).collect::<Vec<_>>();
        let set = |q: &mut Project, k: usize, v: &str| {
            let at = q.custom_fields.iter().position(|c| c.name == names[k]).unwrap();
            let v = q.custom_input(at, v).unwrap();
            q.set_custom_value(row, at, v);
        };
        assert_eq!(values(&p), ["1250.75", "2026-04-01 10:15", "2026-04-03 17:00", "1.5 days", "Yes", "Yes", "42.5", "Hello"]);

        let first = build_mpp(Template::Seed, &p).unwrap();
        let q = read_mpp_bytes(first.clone(), "first").unwrap();
        assert_eq!(values(&q), values(&p));
        assert!(p.custom_fields.iter().all(|c| q.custom_fields.iter().any(|d| d.name == c.name && d.kind() == c.kind())));
        assert_eq!((q.tasks[row].mode, q.tasks[row].start, q.tasks[row].finish), (TaskMode::Manual, start, finish));

        // values change in place
        let mut e = q.clone();
        for (k, v) in ["$99", "5 Apr 2026 9:00", "", "90 mins", "Yes", "Yes", "0", "Bye"].iter().enumerate() {
            set(&mut e, k, v);
        }
        assert!(crate::mppwrite::unsupported_changes(&q, &e).is_empty());
        let (second, _, _) = crate::mppwrite::write_mpp_bytes(first.clone(), &q, &e).unwrap();
        let r = read_mpp_bytes(second, "second").unwrap();
        assert_eq!(values(&r), ["99", "2026-04-05 09:00", "", "1.5 hrs", "Yes", "Yes", "0", "Bye"]);

        // a flag that changes needs the file rebuilt
        let mut f = q.clone();
        set(&mut f, 4, "no");
        assert!(!crate::mppwrite::unsupported_changes(&q, &f).is_empty());
        let third = build_mpp(Template::Original(&first, &q), &f).unwrap();
        let r = read_mpp_bytes(third, "third").unwrap();
        assert_eq!(values(&r)[4..6], ["", "Yes"]);
        assert_eq!((r.tasks[row].start, r.tasks[row].finish), (start, finish));
    }

    /// A cost resource is kept as one: in a new file, and when a resource becomes one.
    #[test]
    fn cost_resources_read_back() {
        let mut p = Project::sample(day());
        let mut c = Resource::new(p.next_res_uid, "Travel");
        c.kind = ResKind::Cost;
        c.cost_per_use = 250.0;
        p.next_res_uid += 1;
        p.resources.push(c.clone());
        let leaf = p.tasks.iter().position(|t| !t.summary).unwrap();
        p.tasks[leaf].assignments.push(Assignment::new(c.uid, 1.0, 0));
        p.schedule();
        let first = build_mpp(Template::Seed, &p).unwrap();
        let q = read_mpp_bytes(first.clone(), "x").unwrap();
        let kinds = |q: &Project| q.resources.iter().map(|r| (r.uid, r.kind)).collect::<Vec<_>>();
        assert_eq!(kinds(&q), kinds(&p));
        // a work resource becomes a cost resource, and the cost one a material one
        let mut e = q.clone();
        let w = e.resources.iter().position(|r| r.kind == ResKind::Work).unwrap();
        e.resources[w].kind = ResKind::Cost;
        let k = e.resources.iter().position(|r| r.uid == c.uid).unwrap();
        e.resources[k].kind = ResKind::Material;
        for t in e.tasks.iter_mut() {
            t.assignments.retain(|a| a.res != e.resources[w].uid && a.res != c.uid);
        }
        e.schedule();
        let second = build_mpp(Template::Original(&first, &q), &e).unwrap();
        assert_eq!(kinds(&read_mpp_bytes(second, "y").unwrap()), kinds(&e));
    }

    /// A task that becomes a summary takes the meta data of a summary task, and keeps its
    /// custom flags (which are bits of it).
    #[test]
    fn custom_flags_survive_a_task_becoming_a_summary() {
        let mut p = Project::sample(day());
        let id = task_field_id("Flag3").unwrap();
        p.custom_fields = vec![CustomField { name: "Checked".into(), field: "Flag3".into(), field_id: 0x0B40_0000 + id as u32, numeric: false }];
        let row = p.tasks.iter().position(|t| !t.summary && p.tasks.iter().filter(|x| x.level > t.level).count() == 0).unwrap();
        let v = p.custom_input(0, "yes").unwrap();
        p.set_custom_value(row, 0, v);
        p.schedule();
        let first = build_mpp(Template::Seed, &p).unwrap();
        let q = read_mpp_bytes(first.clone(), "x").unwrap();
        assert_eq!(q.custom_value(row, 0), "Yes");
        // a new task indented under it
        let mut e = q.clone();
        let uid = e.alloc_uid();
        let mut t = Task::new(uid, "Child", e.minutes_per_day);
        t.level = e.tasks[row].level + 1;
        e.tasks.insert(row + 1, t);
        e.normalize_levels();
        e.schedule();
        assert!(e.tasks[row].summary);
        let second = build_mpp(Template::Original(&first, &q), &e).unwrap();
        assert_eq!(read_mpp_bytes(second, "y").unwrap().custom_value(row, 0), "Yes");
    }

    /// A date a .mpp file can't hold is refused with a reason that says so.
    #[test]
    fn dates_a_file_cant_hold_are_refused_clearly() {
        let mut p = Project::sample(day());
        let leaf = p.tasks.iter().position(|t| !t.summary).unwrap();
        p.tasks[leaf].deadline = NaiveDate::from_ymd_opt(1984, 1, 2).unwrap().and_hms_opt(17, 0, 0);
        let e = build_mpp(Template::Seed, &p).unwrap_err().to_string();
        assert!(e.contains("deadline") && e.contains("can only hold dates"), "{e}");
    }

    #[test]
    fn many_field_name_entries_are_read_in_linear_time() {
        // 100,000 entries pointing at one long text without an end
        let n = 100_000usize;
        let text: Vec<u8> = std::iter::repeat_n([65u8, 0], 200_000).flatten().collect();
        let len = 8 + 8 * n + text.len();
        let mut old = vec![];
        old.extend((len as u32).to_le_bytes());
        old.extend((len as u32).to_le_bytes());
        old.extend((n as u32).to_le_bytes());
        for k in 0..n {
            old.extend((0x0B40_0000u32 + k as u32).to_le_bytes());
            old.extend(((8 + 8 * n) as u32).to_le_bytes());
        }
        old.extend(text);
        let t = std::time::Instant::now();
        assert!(with_field_names(&old, [(0x0B40_0001, "Name")].into_iter()).is_none());
        assert!(t.elapsed().as_secs() < 5);
        // a sound block
        let mut ok = vec![];
        ok.extend(20u32.to_le_bytes());
        ok.extend(20u32.to_le_bytes());
        ok.extend(1u32.to_le_bytes());
        ok.extend(0x0B40_0001u32.to_le_bytes());
        ok.extend(16u32.to_le_bytes());
        ok.extend([65, 0, 0, 0]);
        let new = with_field_names(&ok, [(0x0B40_0002, "B")].into_iter()).unwrap();
        assert_eq!(crate::mpp::u32_at(&new, 8), Some(2));
    }
}
