//! Full .mpp builder (Project 2010+ format) starting from a seed or original template.

use crate::calendar::Periods;
use crate::model::*;
use crate::mpp::{
    application_version, cal_triple, copy_budget, epoch, f64_at, fid::*, fixed_layout, i32_at, is_elapsed_unit,
    link_layout_votes, min_to_tenths, next_offset, parse_props, summary_actuals, text_ends, u16_at, u32_at,
    work_res_bit, FieldMap, MppFile, COST_RES_BIT, FIELD_MAP_ASSN, FIELD_MAP_RES, FIELD_MAP_TASK, MAX_FIELD_NAME_CHARS,
};
use crate::mppwrite::{text_to_rtf, timestamp_bytes, utf16_bytes};
use chrono::{NaiveDate, NaiveDateTime};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const SEED: &[u8] = include_bytes!("../assets/new-project.mpp");
const UNIT_HOURS: u16 = 5;
const UNIT_DAYS: u16 = 7;
const TASK_FIELD_NAMES: u32 = 0x0440_0001;
const KEEP_BASELINE_KEYS: [u16; 6] = [1, 6, T_BASELINE_DURATION, T_BASELINE_START, T_BASELINE_FINISH, T_BASELINE_DURATION_UNITS];
const FMTID_SI: Guid = [0xE0, 0x85, 0x9F, 0xF2, 0xF9, 0x4F, 0x68, 0x10, 0xAB, 0x91, 0x08, 0x00, 0x2B, 0x27, 0xB3, 0xD9];
const FMTID_DSI: Guid = [0x02, 0xD5, 0xCD, 0xD5, 0x9C, 0x2E, 0x1B, 0x10, 0x93, 0x97, 0x08, 0x00, 0x2B, 0x2C, 0xF9, 0xAE];

type Guid = [u8; 16];

fn new_guid() -> Guid {
    use std::{hash::BuildHasher, sync::atomic::{AtomicU64, Ordering}};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let (nanos, n, st) = (chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64, COUNTER.fetch_add(1, Ordering::Relaxed), std::collections::hash_map::RandomState::new());
    let mut g = [0u8; 16];
    for (k, chunk) in g.chunks_mut(8).enumerate() { chunk.copy_from_slice(&st.hash_one((nanos, n, k)).to_le_bytes()); }
    g[7] = (g[7] & 0x0F) | 0x40;
    g[8] = (g[8] & 0x3F) | 0x80;
    g
}

fn tenths_i32(min: i64) -> i32 { min_to_tenths(min).clamp(i32::MIN as i64, i32::MAX as i64) as i32 }
fn prop_text(s: &str) -> Vec<u8> { let mut v: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect(); v.extend([0; 4]); v }
fn day_number(d: NaiveDate) -> u16 { (d - epoch().date()).num_days().clamp(0, 65534) as u16 }

enum FVal<'a> { U16(u16), I32(i32), F64(f64), Ts(Option<NaiveDateTime>), Tenths(i64), Bytes(&'a [u8]) }

#[derive(Clone, Default)]
struct Rec { meta: Vec<u8>, data: Vec<u8>, meta2: Vec<u8>, data2: Vec<u8>, var: BTreeMap<u16, Vec<u8>>, uid: Option<i32> }

struct Table {
    name: &'static str, hdr: Vec<u8>, hdr2: Option<Vec<u8>>, vhdr: Option<Vec<u8>>,
    has_var_data: bool, var_prefix: u32, front: Vec<Rec>, recs: Vec<Rec>,
}

fn rec_get<'a>(fm: &FieldMap, r: &'a Rec, field: u16, len: usize) -> Option<&'a [u8]> {
    let &(blk, off) = fm.fixed.get(&field)?.first()?;
    (if blk == 0 { &r.data } else { &r.data2 }).get(off..off + len)
}
fn rec_i32(fm: &FieldMap, r: &Rec, field: u16) -> Option<i32> { rec_get(fm, r, field, 4).and_then(|b| i32_at(b, 0)) }
fn rec_f64(fm: &FieldMap, r: &Rec, field: u16) -> Option<f64> { rec_get(fm, r, field, 8).and_then(|b| f64_at(b, 0)).filter(|v| v.is_finite()) }
fn rec_guid(fm: &FieldMap, r: &Rec, field: u16) -> Option<Guid> {
    rec_get(fm, r, field, 16).and_then(|b| b.try_into().ok()).filter(|g: &Guid| g.iter().any(|&x| x != 0))
}
fn rec_put_bytes(fm: &FieldMap, r: &mut Rec, field: u16, bytes: &[u8]) {
    if let Some(places) = fm.fixed.get(&field) {
        for &(blk, off) in places {
            let buf = if blk == 0 { &mut r.data } else { &mut r.data2 };
            if off + bytes.len() <= buf.len() { buf[off..off + bytes.len()].copy_from_slice(bytes); }
        }
    }
}
fn rec_put(fm: &FieldMap, r: &mut Rec, field: u16, v: FVal<'_>) {
    match v {
        FVal::U16(x) => rec_put_bytes(fm, r, field, &x.to_le_bytes()),
        FVal::I32(x) => rec_put_bytes(fm, r, field, &x.to_le_bytes()),
        FVal::F64(x) => rec_put_bytes(fm, r, field, &x.to_le_bytes()),
        FVal::Ts(d) => rec_put_bytes(fm, r, field, &timestamp_bytes(d)),
        FVal::Tenths(m) => rec_put_bytes(fm, r, field, &tenths_i32(m).to_le_bytes()),
        FVal::Bytes(b) => rec_put_bytes(fm, r, field, b),
    }
}
fn rec_put_all(fm: &FieldMap, r: &mut Rec, items: &[(u16, FVal<'_>)]) {
    for (f, v) in items {
        match *v {
            FVal::U16(x) => rec_put_bytes(fm, r, *f, &x.to_le_bytes()),
            FVal::I32(x) => rec_put_bytes(fm, r, *f, &x.to_le_bytes()),
            FVal::F64(x) => rec_put_bytes(fm, r, *f, &x.to_le_bytes()),
            FVal::Ts(d) => rec_put_bytes(fm, r, *f, &timestamp_bytes(d)),
            FVal::Tenths(m) => rec_put_bytes(fm, r, *f, &tenths_i32(m).to_le_bytes()),
            FVal::Bytes(b) => rec_put_bytes(fm, r, *f, b),
        }
    }
}

fn copy_meta_keep_off(dst: &mut Vec<u8>, src: &[u8]) {
    let off = dst.get(4..8).map(|s| s.to_vec());
    *dst = src.to_vec();
    if let (Some(o), true) = (off, dst.len() >= 8) { dst[4..8].copy_from_slice(&o); }
}

fn fixed_block_items(meta: &[u8], data: &[u8], isz: usize, offs: &[usize]) -> Vec<(Vec<u8>, Vec<u8>, usize)> {
    let mut sorted = offs.to_vec();
    sorted.sort(); sorted.dedup();
    let (mut seen, mut budget) = (HashSet::new(), copy_budget(data.len()));
    offs.iter().enumerate().map(|(k, &o)| {
        let item = meta.get(16 + k * isz..16 + (k + 1) * isz).unwrap_or(&[]).to_vec();
        let end = next_offset(&sorted, o, data.len());
        let rec = if o < end && seen.insert(o) && end - o <= budget { budget -= end - o; data[o..end].to_vec() } else { vec![] };
        (item, rec, o)
    }).collect()
}

fn read_table(f: &mut MppFile, name: &'static str, uid_of: &dyn Fn(&Rec) -> Option<i32>, deleted: &dyn Fn(&Rec) -> bool) -> Result<Table, String> {
    let meta = f.read(&format!("{name}/FixedMeta")).ok_or_else(|| format!("The template has no {name} table."))?;
    let data = f.read(&format!("{name}/FixedData")).unwrap_or_default();
    if meta.len() < 16 || u32_at(&meta, 0) != Some(0xFADFADBA) { return Err(format!("The {name} table of the template has an unexpected layout.")); }
    let (isz, offs) = fixed_layout(&meta, &data).unwrap_or((0, vec![]));
    let items = if isz > 0 { fixed_block_items(&meta, &data, isz, &offs) } else { vec![] };
    let (meta2, data2) = (f.read(&format!("{name}/Fixed2Meta")), f.read(&format!("{name}/Fixed2Data")).unwrap_or_default());
    let items2 = match &meta2 {
        Some(m2) if m2.len() > 16 && !items.is_empty() => {
            let (body, n) = (m2.len() - 16, items.len());
            let isz2 = if body % n == 0 { body / n } else { fixed_layout(m2, &data2).map_or(0, |l| l.0) };
            if isz2 == 0 { vec![] } else {
                let offs2: Vec<_> = (0..body / isz2).map(|k| u32_at(m2, 16 + k * isz2 + 4).unwrap_or(0) as usize).collect();
                fixed_block_items(m2, &data2, isz2, &offs2)
            }
        }
        _ => vec![],
    };
    let (vmeta, vdata) = (f.read(&format!("{name}/VarMeta")), f.read(&format!("{name}/Var2Data")));
    let (mut var, mut var_prefix) = (HashMap::<i32, BTreeMap<u16, Vec<u8>>>::new(), 0u32);
    if let (Some(vm), Some(vd)) = (&vmeta, &vdata) {
        if vm.len() >= 24 && u32_at(vm, 0) == Some(0xFADFADBA) {
            let (n, mut budget) = (u32_at(vm, 8).unwrap_or(0) as usize, copy_budget(vd.len()));
            for k in 0..n {
                let (Some(uid), Some(off), Some(typ)) = (i32_at(vm, 24 + k * 12), u32_at(vm, 28 + k * 12), u32_at(vm, 32 + k * 12)) else { break };
                var_prefix = typ >> 16;
                let off = off as usize;
                let Some(size) = i32_at(vd, off) else { continue };
                if size < 0 || off.saturating_add(4 + size as usize) > vd.len() || size as usize > budget { continue; }
                budget -= size as usize;
                var.entry(uid).or_default().insert((typ & 0xFFFF) as u16, vd[off + 4..off + 4 + size as usize].to_vec());
            }
        }
    }
    let (mut seen, mut seen_uid, mut front, mut recs) = (HashSet::new(), HashSet::new(), vec![], vec![]);
    for (k, (meta, data, o)) in items.into_iter().enumerate() {
        if !seen.insert(o) { continue; }
        let (meta2, data2) = items2.get(k).map(|(m, d, _)| (m.clone(), d.clone())).unwrap_or_default();
        let mut r = Rec { meta, data, meta2, data2, var: BTreeMap::new(), uid: None };
        if r.meta.first().is_some_and(|b| b & 0x04 != 0) && recs.is_empty() { front.push(r); continue; }
        if deleted(&r) { continue; }
        r.uid = uid_of(&r);
        if let Some(u) = r.uid {
            if !seen_uid.insert(u) { continue; }
            r.var = var.remove(&u).unwrap_or_default();
        }
        recs.push(r);
    }
    Ok(Table {
        name, hdr: meta[..16].to_vec(), hdr2: meta2.map(|m| m[..16.min(m.len())].to_vec()),
        vhdr: vmeta.filter(|m| m.len() >= 24).map(|m| m[..24].to_vec()), has_var_data: vdata.is_some(), var_prefix, front, recs,
    })
}

fn write_fixed_block(f: &mut MppFile, path_m: &str, path_d: &str, hdr: &[u8], items: impl Iterator<Item = (Vec<u8>, Vec<u8>)>, pad_meta: usize) -> Result<(), String> {
    let (mut meta, mut data, mut count) = (hdr.to_vec(), vec![], 0u32);
    for (mut item, rec) in items {
        if pad_meta > 0 { item.resize(pad_meta, 0); }
        if item.len() >= 8 { item[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes()); }
        meta.extend(item);
        data.extend(rec);
        count += 1;
    }
    if meta.len() >= 16 {
        meta[8..12].copy_from_slice(&count.to_le_bytes());
        meta[12..16].copy_from_slice(&(data.len() as u32).to_le_bytes());
    }
    f.write(path_m, &meta)?;
    f.write(path_d, &data)
}

fn write_table(f: &mut MppFile, t: &Table, recs: &[Rec], default_prefix: u32) -> Result<(), String> {
    let all: Vec<&Rec> = t.front.iter().chain(recs.iter()).collect();
    write_fixed_block(f, &format!("{}/FixedMeta", t.name), &format!("{}/FixedData", t.name), &t.hdr, all.iter().map(|r| (r.meta.clone(), r.data.clone())), 0)?;
    if let Some(h2) = &t.hdr2 {
        let isz2 = all.iter().map(|r| r.meta2.len()).max().unwrap_or(0);
        write_fixed_block(f, &format!("{}/Fixed2Meta", t.name), &format!("{}/Fixed2Data", t.name), h2, all.iter().map(|r| (r.meta2.clone(), r.data2.clone())), isz2)?;
    }
    if let Some(vh) = &t.vhdr {
        let prefix = if t.var_prefix != 0 { t.var_prefix } else { default_prefix };
        let mut entries: Vec<_> = recs.iter().filter_map(|r| r.uid.map(|u| (u, &r.var))).flat_map(|(u, v)| v.iter().map(move |(&k, b)| (u, k, b))).collect();
        entries.sort_by_key(|e| (e.0, e.1));
        let (mut vmeta, mut vdata) = (vh.clone(), vec![]);
        for (u, k, v) in &entries {
            vmeta.extend(u.to_le_bytes()); vmeta.extend((vdata.len() as u32).to_le_bytes()); vmeta.extend(((prefix << 16) | *k as u32).to_le_bytes());
            vdata.extend((v.len() as i32).to_le_bytes()); vdata.extend(v.iter());
        }
        vmeta[8..12].copy_from_slice(&(entries.len() as u32).to_le_bytes());
        vmeta[20..24].copy_from_slice(&(vdata.len() as u32).to_le_bytes());
        f.write(&format!("{}/VarMeta", t.name), &vmeta)?;
        if t.has_var_data || !vdata.is_empty() { f.write(&format!("{}/Var2Data", t.name), &vdata)?; }
    }
    Ok(())
}

fn edit_props(b: &[u8], changes: &HashMap<u32, Vec<u8>>, trailer: Option<&[u8]>) -> Vec<u8> {
    if b.len() < 16 { return b.to_vec(); }
    let (count, mut out, mut i, mut n) = (u16_at(b, 12).unwrap_or(0) as usize, b[..16].to_vec(), 16, 0);
    while n < count && i + 12 <= b.len() {
        let (size, key) = (i32_at(b, i).unwrap_or(0), u32_at(b, i + 4).unwrap_or(0));
        if size < 0 || i + 12 + size as usize > b.len() { break; }
        let val = changes.get(&key).map(Vec::as_slice).unwrap_or(&b[i + 12..i + 12 + size as usize]);
        out.extend((val.len() as i32).to_le_bytes());
        out.extend(&b[i + 4..i + 12]);
        out.extend(val);
        if val.len() % 2 != 0 { out.push(0); }
        i += 12 + size as usize + (size as usize % 2);
        n += 1;
    }
    let entries_end = out.len();
    match trailer { Some(t) if i < b.len() => out.extend(t), _ => out.extend(&b[i.min(b.len())..]) }
    for at in [0, 4] {
        let new = match u32_at(b, at) {
            Some(v) if v == b.len() as u32 - 4 => Some(out.len() as u32 - 4),
            Some(v) if v == i as u32 - 4 => Some(entries_end as u32 - 4),
            _ => None,
        };
        if let Some(v) = new { out[at..at + 4].copy_from_slice(&v.to_le_bytes()); }
    }
    out
}

fn saved_by_trailer(old: &[u8], name: &str) -> Vec<u8> {
    let text: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let key = old.get(4..8).map(|k| k.to_vec()).unwrap_or_else(|| 0x3540_000Bu32.to_le_bytes().to_vec());
    [1u32.to_le_bytes().as_slice(), &key, &(text.len() as u32).to_le_bytes(), &text].concat()
}

fn currency_code(s: &str) -> Option<&'static str> {
    Some(match s.trim() { "$" => "USD", "€" => "EUR", "£" => "GBP", "₺" | "TL" => "TRY", "¥" => "JPY", "₹" => "INR", "CHF" => "CHF", _ => return None })
}

enum PropValue<'a> { I2(u16), Text(&'a str) }

fn property_set(fmtid: Guid, props: &[(u32, PropValue<'_>)]) -> Vec<u8> {
    let (mut section, mut values, head) = (vec![], vec![], 8 + props.len() * 8);
    for (id, v) in props {
        section.extend(id.to_le_bytes()); section.extend(((head + values.len()) as u32).to_le_bytes());
        match v {
            PropValue::I2(n) => { values.extend(2u32.to_le_bytes()); values.extend(n.to_le_bytes()); values.extend([0, 0]); }
            PropValue::Text(s) => {
                let bytes: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
                values.extend(0x1Eu32.to_le_bytes()); values.extend(((bytes.len() + 1) as u32).to_le_bytes());
                values.extend(&bytes); values.push(0);
                while values.len() % 4 != 0 { values.push(0); }
            }
        }
    }
    let mut out = vec![0xFE, 0xFF, 0, 0];
    out.extend(0x0002_0006u32.to_le_bytes()); out.extend([0u8; 16]); out.extend(1u32.to_le_bytes());
    out.extend(fmtid); out.extend(48u32.to_le_bytes());
    out.extend(((head + values.len()) as u32).to_le_bytes()); out.extend((props.len() as u32).to_le_bytes());
    out.extend(section); out.extend(values);
    out
}

struct TaskBits { milestone: (usize, u8), effort_driven: (usize, u8), ignore_resource_calendar: (usize, u8), manual: (usize, u8) }
fn task_bits(app: u32) -> TaskBits {
    if app <= 14 { TaskBits { milestone: (8, 0x20), effort_driven: (11, 0x10), ignore_resource_calendar: (10, 0x02), manual: (8, 0x08) } }
    else { TaskBits { milestone: (10, 0x02), effort_driven: (13, 0x08), ignore_resource_calendar: (17, 0x20), manual: (8, 0x80) } }
}
fn set_bit(buf: &mut [u8], (at, mask): (usize, u8), on: bool) { if let Some(b) = buf.get_mut(at) { if on { *b |= mask; } else { *b &= !mask; } } }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role { Normal, Summary, Milestone }
fn role_of(t: &Task) -> Role { if t.summary { Role::Summary } else if t.is_milestone() { Role::Milestone } else { Role::Normal } }

pub enum Template<'a> { Seed, Original(&'a [u8], &'a Project), Fresh(&'a [u8], &'a Project) }

#[derive(Debug)]
pub enum BuildError { Template(String), Failed(String) }
impl std::fmt::Display for BuildError { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { match self { Self::Template(e) | Self::Failed(e) => f.write_str(e) } } }
impl From<String> for BuildError { fn from(e: String) -> Self { Self::Failed(e) } }
impl From<BuildError> for String { fn from(e: BuildError) -> Self { e.to_string() } }
fn unusable(e: impl Into<String>) -> BuildError { BuildError::Template(e.into()) }

pub fn build_mpp(template: Template, p: &Project) -> Result<Vec<u8>, BuildError> {
    let (bytes, base, keep) = match template {
        Template::Seed => (SEED.to_vec(), crate::mpp::read_mpp_bytes(SEED.to_vec(), "Project1").map_err(unusable)?, false),
        Template::Original(b, base) => (b.to_vec(), base.clone(), true),
        Template::Fresh(b, base) => (b.to_vec(), base.clone(), false),
    };
    crate::mppwrite::check_dates(p)?;
    let mut p = p.clone();
    p.normalize_levels();
    for uid in p.resources.iter().filter(|r| r.kind != ResKind::Cost).map(|r| r.uid).collect::<Vec<_>>() { p.ensure_resource_calendar(uid); }
    let out = build(&bytes, &base, keep, &p)?;
    check(&out, &p)?;
    Ok(out)
}

fn build(bytes: &[u8], tp: &Project, keep: bool, p: &Project) -> Result<Vec<u8>, BuildError> {
    let mut f = MppFile::open_114(bytes.to_vec(), "Only files in the format of Project 2010 or later can be used to save a .mpp file.").map_err(unusable)?;
    let app = f.read_root("/\u{1}CompObj").and_then(|b| application_version(&b)).unwrap_or(14);
    let props_raw = f.read("Props").ok_or_else(|| unusable("The template has no project settings."))?;
    let props = parse_props(&props_raw);
    let parse_lay = |keys: &[u32], pfx: u32, what: &str, need: &[u16]| -> Result<FieldMap, BuildError> {
        let lay = keys.iter().rev().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, pfx)).ok_or_else(|| unusable(format!("The template has no {what} layout.")))?;
        if need.iter().any(|f| !lay.has(*f)) { return Err(unusable(format!("The template's {what} layout isn't one PlanDeck can write."))); }
        Ok(lay)
    };
    let tlay = parse_lay(&FIELD_MAP_TASK, 0x0B40, "task", &[T_UID, T_ID, T_OUTLINE_LEVEL])?;
    let rlay = parse_lay(&FIELD_MAP_RES, 0x0C40, "resource", &[R_UID, R_ID, R_MAX_UNITS])?;
    let alay = parse_lay(&FIELD_MAP_ASSN, 0x0F40, "assignment", &[A_UID, A_TASK, A_RES])?;
    let (now, pcal) = (chrono::Local::now().naive_local(), p.calendar());

    // Pre-read template assignments so unchanged costs carry over
    let atab = read_table(&mut f, "TBkndAssn", &|r| rec_i32(&alay, r, A_UID), &|r| r.meta.first().is_some_and(|b| *b != 0)).map_err(unusable)?;
    let asg_by_key: HashMap<(i32, i32), &Rec> = atab.recs.iter().filter_map(|r| Some(((rec_i32(&alay, r, A_TASK)?, rec_i32(&alay, r, A_RES)?), r))).collect();
    let template_asg: HashMap<(u32, u32), _> = tp.tasks.iter().flat_map(|t| t.assignments.iter().map(move |a| ((t.uid, a.res), (a.units, a.work, t.start, t.finish, t.percent)))).collect();
    let unchanged = |t: &Task, a: &Assignment| keep && template_asg.get(&(t.uid, a.res)).is_some_and(|o| *o == (a.units, a.work, t.start, t.finish, t.percent));
    let kept_cost: HashMap<(u32, u32), (f64, f64)> = p.tasks.iter().flat_map(|t| t.assignments.iter().map(move |a| (t, a)))
        .filter(|(t, a)| unchanged(t, a))
        .filter_map(|(t, a)| { let r = asg_by_key.get(&(t.uid as i32, a.res as i32))?; Some(((t.uid, a.res), (rec_f64(&alay, r, A_COST)? / 100.0, rec_f64(&alay, r, A_ACTUAL_COST)? / 100.0))) })
        .collect();
    let res_of: HashMap<u32, &Resource> = p.resources.iter().map(|r| (r.uid, r)).collect();
    let asg_cost = |t: &Task, a: &Assignment| -> (f64, f64) {
        kept_cost.get(&(t.uid, a.res)).copied().unwrap_or_else(|| {
            let c = res_of.get(&a.res).map_or(0.0, |r| if r.kind == ResKind::Cost { r.cost_per_use } else { r.assignment_cost(a.units, a.work) });
            (c, c * t.percent.min(100) as f64 / 100.0)
        })
    };
    let asg_work = |a: &Assignment| match res_of.get(&a.res).map(|r| r.kind) { Some(ResKind::Work) | None => a.work.max(0) as f64, _ => 0.0 };

    // Tasks
    let ttab = read_table(&mut f, "TBkndTask", &|r| rec_i32(&tlay, r, T_UID), &|r| u32_at(&r.meta, 0).is_some_and(|m| m & 2 != 0)).map_err(unusable)?;
    let template_roles: HashMap<u32, Role> = tp.tasks.iter().map(|t| (t.uid, role_of(t))).collect();
    let by_uid: HashMap<i32, &Rec> = ttab.recs.iter().filter_map(|r| r.uid.map(|u| (u, r))).collect();
    let proto = |role: Role| {
        let pick = |w: Role| tp.tasks.iter().find(|t| role_of(t) == w).and_then(|t| by_uid.get(&(t.uid as i32)).copied());
        match role { Role::Normal => pick(Role::Normal).or_else(|| pick(Role::Milestone)), Role::Milestone => pick(Role::Milestone).or_else(|| pick(Role::Normal)), Role::Summary => pick(Role::Summary) }
    };
    let (bits, parents, wbs, n) = (task_bits(app), p.parents(), p.wbs_numbers(), p.tasks.len());
    let root = by_uid.get(&0).copied().cloned().ok_or_else(|| unusable("The template has no project summary task."))?;
    let root_guid = if keep { rec_guid(&tlay, &root, T_GUID).unwrap_or_else(new_guid) } else { new_guid() };
    let mut tguid = HashMap::from([(0u32, root_guid)]);
    for t in &p.tasks { tguid.insert(t.uid, if keep { by_uid.get(&(t.uid as i32)).and_then(|r| rec_guid(&tlay, r, T_GUID)) } else { None }.unwrap_or_else(new_guid)); }

    let (mut work, mut cost, mut actual_work, mut actual_cost) = (vec![0f64; n], vec![0f64; n], vec![0f64; n], vec![0f64; n]);
    for (i, t) in p.tasks.iter().enumerate().filter(|(_, t)| !t.summary) {
        for a in &t.assignments { let (c, ac) = asg_cost(t, a); work[i] += asg_work(a); cost[i] += c; actual_cost[i] += ac; }
        actual_work[i] = work[i] * t.percent.min(100) as f64 / 100.0;
    }
    for i in (0..n).rev() {
        if let Some(pi) = parents[i] { work[pi] += work[i]; cost[pi] += cost[i]; actual_work[pi] += actual_work[i]; actual_cost[pi] += actual_cost[i]; }
    }
    let idx = p.rows_by_uid();
    let mut free: HashMap<u32, i64> = p.tasks.iter().map(|t| (t.uid, t.slack.max(0))).collect();
    for s in &p.tasks {
        for l in &s.preds {
            if let Some(&pi) = idx.get(&l.pred) {
                let pt = &p.tasks[pi];
                let room = if l.kind == LinkType::FS { p.task_calendar(pt).work_between(pt.finish, s.start) - l.lag } else { 0 };
                let e = free.entry(pt.uid).or_insert(0);
                *e = (*e).min(room.max(0));
            }
        }
    }
    let actual = summary_actuals(p);
    let mut out_tasks = Vec::with_capacity(n + 1);
    {
        let mut r = root.clone();
        let start = p.tasks.iter().map(|t| t.start).min().unwrap_or_else(|| pcal.next_start(p.start.and_hms_opt(0, 0, 0).unwrap()));
        let finish = p.tasks.iter().map(|t| t.finish).max().unwrap_or(start);
        let dur = pcal.work_between(start, finish);
        let leaf_dur: i64 = p.tasks.iter().filter(|t| !t.summary).map(|t| t.duration).sum();
        let done: i64 = p.tasks.iter().filter(|t| !t.summary).map(|t| t.duration * t.percent.min(100) as i64 / 100).sum();
        let pct = if leaf_dur > 0 { (done * 100 / leaf_dur) as u16 } else { 0 };
        let (tw, tc, taw, tac) = (0..n).filter(|i| parents[*i].is_none()).fold((0.0, 0.0, 0.0, 0.0), |(w, c, aw, ac), i| (w + work[i], c + cost[i], aw + actual_work[i], ac + actual_cost[i]));
        let first_act = p.tasks.iter().filter_map(|t| t.actual_start).min();
        let all_done = !p.tasks.is_empty() && p.tasks.iter().all(|t| t.summary || t.actual_finish.is_some());
        use FVal::*;
        rec_put_all(&tlay, &mut r, &[
            (T_START, Ts(Some(start))), (T_EARLY_START, Ts(Some(start))), (T_LATE_START, Ts(Some(start))),
            (T_FINISH, Ts(Some(finish))), (T_EARLY_FINISH, Ts(Some(finish))), (T_LATE_FINISH, Ts(Some(finish))),
            (T_DURATION, Tenths(dur)), (T_MANUAL_DURATION, Tenths(dur)),
            (T_ACTUAL_DURATION, Tenths(dur * pct as i64 / 100)), (T_REMAINING_DURATION, Tenths(dur - dur * pct as i64 / 100)),
            (T_PERCENT, U16(pct)), (T_PERCENT_WORK, U16(if tw > 0.0 { (taw * 100.0 / tw).round() as u16 } else { pct })),
            (T_WORK, F64(tw * 1000.0)), (T_ACTUAL_WORK, F64(taw * 1000.0)), (T_REMAINING_WORK, F64((tw - taw) * 1000.0)),
            (T_COST, F64(tc * 100.0)), (T_ACTUAL_COST, F64(tac * 100.0)), (T_REMAINING_COST, F64((tc - tac) * 100.0)),
            (T_ACTUAL_START, Ts(first_act)), (T_ACTUAL_FINISH, Ts(all_done.then_some(finish))),
            (T_GUID, Bytes(&root_guid)), (T_SEQUENCE, F64(1.0)),
        ]);
        if !keep { rec_put(&tlay, &mut r, T_CREATED, Ts(Some(now))); r.var.retain(|k, _| KEEP_BASELINE_KEYS.contains(k)); }
        r.var.insert(T_NAME, utf16_bytes(&p.name));
        out_tasks.push(r);
    }
    for (i, t) in p.tasks.iter().enumerate() {
        let (uid, role) = (t.uid as i32, role_of(t));
        let own = keep.then(|| by_uid.get(&uid).copied()).flatten();
        let mut meta_replaced = false;
        let mut r = match own {
            Some(x) => {
                let mut r = x.clone();
                if (template_roles.get(&t.uid).copied().unwrap_or(role) == Role::Summary) != (role == Role::Summary) {
                    if let Some(pr) = proto(role) { copy_meta_keep_off(&mut r.meta, &pr.meta); copy_meta_keep_off(&mut r.meta2, &pr.meta2); meta_replaced = true; }
                }
                r
            }
            None => {
                let mut r = proto(role).or_else(|| proto(Role::Normal)).ok_or_else(|| unusable("The template has no task to start new tasks from."))?.clone();
                r.var.retain(|k, _| KEEP_BASELINE_KEYS.contains(k));
                rec_put(&tlay, &mut r, T_CREATED, FVal::Ts(Some(now)));
                r
            }
        };
        r.uid = Some(uid);
        let (parent_uid, cal, dur, pct) = (parents[i].map_or(0, |pi| p.tasks[pi].uid), p.task_calendar(t), t.duration.max(0), t.percent.min(100) as i64);
        let actual_dur = if pct >= 100 { dur } else { dur * pct / 100 };
        let (stop, resume) = if pct > 0 && pct < 100 { let s = t.actual_start.map(|a| cal.add(a, actual_dur)); (s, s) }
            else if pct >= 100 { (t.actual_finish.or(Some(t.finish)), None) } else { (None, None) };
        if own.is_none() { rec_put(&tlay, &mut r, T_FIXED_COST, FVal::F64(0.0)); }
        let fixed_cost = rec_f64(&tlay, &r, T_FIXED_COST).map_or(0.0, |v| v / 100.0);
        let (total_cost, act_cost) = (cost[i] + fixed_cost, actual_cost[i] + fixed_cost * pct as f64 / 100.0);
        let pguid = tguid.get(&parent_uid).copied().unwrap_or(root_guid);
        use FVal::*;
        rec_put_all(&tlay, &mut r, &[
            (T_UID, I32(uid)), (T_ID, I32(i as i32 + 1)), (T_OUTLINE_LEVEL, U16(t.level.max(1) as u16)),
            (T_PARENT, I32(parent_uid as i32)), (T_GUID, Bytes(&tguid[&t.uid])), (T_PARENT_GUID, Bytes(&pguid)),
            (T_SEQUENCE, F64(i as f64 + 2.0)), (T_DURATION, Tenths(dur)), (T_MANUAL_DURATION, Tenths(dur)),
            (T_MANUAL_DURATION_UNITS, U16(UNIT_DAYS)), (T_ACTUAL_DURATION, Tenths(actual_dur)),
            (T_REMAINING_DURATION, Tenths(dur - actual_dur)), (T_PERCENT, U16(pct as u16)),
            (T_PERCENT_WORK, U16(if work[i] > 0.0 { (actual_work[i] * 100.0 / work[i]).round() as u16 } else { pct as u16 })),
            (T_START, Ts(Some(t.start))), (T_FINISH, Ts(Some(t.finish))), (T_EARLY_START, Ts(Some(t.start))),
            (T_EARLY_FINISH, Ts(Some(t.finish))), (T_LATE_START, Ts(Some(t.late_start))), (T_LATE_FINISH, Ts(Some(t.late_finish))),
            (T_ACTUAL_START, Ts(actual[i].0)), (T_ACTUAL_FINISH, Ts(actual[i].1)), (T_STOP, Ts(stop)), (T_RESUME, Ts(resume)),
            (T_CONSTRAINT_TYPE, U16(t.constraint_type.to_ms() as u16)),
            (T_CONSTRAINT_DATE, Ts(t.constraint_type.needs_date().then_some(t.constraint).flatten())),
            (T_DEADLINE, Ts(t.deadline)), (T_PRIORITY, U16(t.priority.min(1000) as u16)),
            (T_TYPE, U16(if t.summary { TaskType::FixedDuration.to_ms() } else { t.task_type.to_ms() } as u16)),
            (T_CALENDAR, I32(t.calendar.filter(|c| p.calendar_by_uid(*c).is_some()).map_or(-1, |c| c as i32))),
            (T_LEVELING_DELAY, I32(0)), (T_FREE_SLACK, Tenths(free.get(&t.uid).copied().unwrap_or(0))),
            (T_START_SLACK, Tenths(t.slack)), (T_FINISH_SLACK, Tenths(t.slack)),
            (T_WORK, F64(work[i] * 1000.0)), (T_ACTUAL_WORK, F64(actual_work[i] * 1000.0)), (T_REMAINING_WORK, F64((work[i] - actual_work[i]) * 1000.0)),
            (T_COST, F64(total_cost * 100.0)), (T_ACTUAL_COST, F64(act_cost * 100.0)), (T_REMAINING_COST, F64((total_cost - act_cost) * 100.0)),
        ]);
        if let Some(u) = rec_get(&tlay, &r, T_DURATION_UNITS, 2).and_then(|b| u16_at(b, 0)).filter(|u| is_elapsed_unit(*u)) { rec_put(&tlay, &mut r, T_DURATION_UNITS, U16(u - 1)); }
        if t.mode == TaskMode::Manual { rec_put(&tlay, &mut r, T_MANUAL_START, Ts(Some(t.start))); }
        set_bit(&mut r.meta, bits.milestone, t.is_milestone() && !t.summary);
        set_bit(&mut r.meta, bits.effort_driven, t.effort_driven && !t.summary);
        set_bit(&mut r.meta, bits.ignore_resource_calendar, t.ignore_resource_calendar);
        set_bit(&mut r.meta2, bits.manual, t.mode == TaskMode::Manual);
        r.var.insert(T_NAME, utf16_bytes(&t.name));
        if t.notes.trim().is_empty() { r.var.remove(&T_NOTES); }
        else if own.and_then(|o| o.var.get(&T_NOTES)).map(|b| crate::mpp::rtf_to_text(b)).as_deref().map(str::trim) != Some(t.notes.trim()) {
            r.var.insert(T_NOTES, text_to_rtf(&t.notes));
        }
        r.var.insert(T_WBS, utf16_bytes(&wbs[i]));
        if own.is_none() || tp.tasks.iter().find(|x| x.uid == t.uid).and_then(|x| x.baseline) != t.baseline {
            match t.baseline {
                Some((bs, bf)) => {
                    r.var.insert(T_BASELINE_START, timestamp_bytes(Some(bs)).to_vec());
                    r.var.insert(T_BASELINE_FINISH, timestamp_bytes(Some(bf)).to_vec());
                    r.var.insert(T_BASELINE_DURATION, tenths_i32(cal.work_between(bs, bf)).to_le_bytes().to_vec());
                    r.var.insert(T_BASELINE_DURATION_UNITS, UNIT_DAYS.to_le_bytes().to_vec());
                }
                None => { r.var.insert(T_BASELINE_START, timestamp_bytes(None).to_vec()); r.var.insert(T_BASELINE_FINISH, timestamp_bytes(None).to_vec()); }
            }
        }
        for (k, cf) in p.custom_fields.iter().enumerate() {
            if cf.field_id >> 16 != 0x0B40 { continue; }
            let (field, v, kind) = ((cf.field_id & 0xFFFF) as u16, t.custom.get(k).map(|s| s.trim()).unwrap_or(""), cf.kind());
            let old = own.and_then(|_| tp.tasks.iter().find(|x| x.uid == t.uid))
                .and_then(|x| tp.custom_fields.iter().position(|g| g.field_id == cf.field_id).and_then(|j| x.custom.get(j)).map(|s| s.trim()));
            if old == Some(v) && !(kind == CustomKind::Flag && meta_replaced) { continue; }
            if kind == CustomKind::Flag {
                let fn_num = task_field_name(field).and_then(|f| f.trim_start_matches("Flag").parse::<u32>().ok()).unwrap_or(0);
                if let Some((at, mask)) = crate::mpp::flag_bit(true, app, fn_num) {
                    let sh = mask.trailing_zeros() as usize / 8;
                    set_bit(&mut r.meta, (at + sh, (mask >> (8 * sh)) as u8), flag_is_set(v));
                }
                continue;
            }
            let units = duration_units_field(field);
            match crate::mppwrite::custom_to_mpp(p, kind, v) {
                Some((b, u)) => { r.var.insert(field, b); if let Some((uf, u)) = units.zip(u) { r.var.insert(uf, u.to_le_bytes().to_vec()); } }
                None => { r.var.remove(&field); if let Some(uf) = units { r.var.remove(&uf); } }
            }
        }
        out_tasks.push(r);
    }
    write_table(&mut f, &ttab, &out_tasks, 0x0B40)?;
    let names: Vec<(u32, String)> = p.custom_fields.iter().filter(|c| c.field_id >> 16 == 0x0B40).filter_map(|c| Some((c.field_id, stored_field_name(&c.name)?))).collect();
    if !names.is_empty() {
        let props_b = f.read("TBkndTask/Props");
        let block = props_b.as_deref().and_then(|b| {
            let old = parse_props(b).remove(&TASK_FIELD_NAMES)?;
            let new = with_field_names(&old, names.iter().map(|(id, n)| (*id, n.as_str())))?;
            Some((old, new))
        });
        match (props_b, block) {
            (Some(pb), Some((old, new))) => if new != old { f.write("TBkndTask/Props", &edit_props(&pb, &HashMap::from([(TASK_FIELD_NAMES, new)]), None))?; },
            _ => {
                let list = names.iter().map(|(_, n)| format!("\"{n}\"")).collect::<Vec<_>>().join(", ");
                return Err(BuildError::Failed(format!("The original file has no place PlanDeck can write the names of the custom columns ({list}) to, so it wasn't saved. Saving as Project XML (.xml) keeps them.")));
            }
        }
    }

    // Calendars (read before resources) & Resources
    let ctab = read_table(&mut f, "TBkndCal", &|r| i32_at(&r.data, if app >= 15 { 8 } else { 0 }), &|_| false).map_err(unusable)?;
    let cal_f = |r: &Rec| cal_triple(app, i32_at(&r.data, 0).unwrap_or(-1), i32_at(&r.data, 4).unwrap_or(-1), i32_at(&r.data, 8).unwrap_or(-1));
    let cal_by_uid: HashMap<i32, &Rec> = ctab.recs.iter().filter_map(|r| r.uid.map(|u| (u, r))).collect();
    let (base_proto, derived_proto) = (ctab.recs.iter().find(|r| cal_f(r).1 < 0 && cal_f(r).0 > 0), ctab.recs.iter().find(|r| cal_f(r).1 > 0));

    let rtab = read_table(&mut f, "TBkndRsc", &|r| rec_i32(&rlay, r, R_UID), &|_| false).map_err(unusable)?;
    let res_by_uid: HashMap<i32, &Rec> = rtab.recs.iter().filter_map(|r| r.uid.map(|u| (u, r))).collect();
    let template_kinds: HashMap<u32, ResKind> = tp.resources.iter().map(|r| (r.uid, r.kind)).collect();
    let res_proto = |kind: ResKind| tp.resources.iter().find(|r| r.kind == kind).and_then(|r| res_by_uid.get(&(r.uid as i32)).copied());
    let (mut rguid, mut out_res, res0) = (HashMap::new(), vec![], res_by_uid.get(&0).copied().cloned());
    if let Some(r0) = &res0 { rguid.insert(0, rec_guid(&rlay, r0, R_GUID).unwrap_or_else(new_guid)); out_res.push(r0.clone()); }
    for r in &p.resources { rguid.insert(r.uid, if keep { res_by_uid.get(&(r.uid as i32)).and_then(|x| rec_guid(&rlay, x, R_GUID)) } else { None }.unwrap_or_else(new_guid)); }
    let mut rwork: HashMap<u32, (f64, f64, f64, f64, f64)> = HashMap::new();
    let (mut res_dirty, mut new_keys) = (HashSet::new(), HashSet::new());
    for t in &p.tasks {
        let pct = t.percent.min(100) as f64 / 100.0;
        for a in &t.assignments {
            new_keys.insert((t.uid, a.res));
            if !unchanged(t, a) { res_dirty.insert(a.res); }
            let (e, w, (c, ac)) = (rwork.entry(a.res).or_default(), asg_work(a), asg_cost(t, a));
            *e = (e.0 + w, e.1 + w * pct, e.2 + c, e.3 + ac, e.4.max(a.units));
        }
    }
    res_dirty.extend(template_asg.keys().filter(|k| !new_keys.contains(k)).map(|k| k.1));
    let wbit = work_res_bit(app);
    for (i, r) in p.resources.iter().enumerate() {
        let (uid, own) = (r.uid as i32, keep.then(|| res_by_uid.get(&(r.uid as i32)).copied()).flatten());
        let mut rec = match own {
            Some(x) if template_kinds.get(&r.uid) == Some(&r.kind) => x.clone(),
            Some(x) => { let mut x = x.clone(); if let Some(pr) = res_proto(r.kind) { copy_meta_keep_off(&mut x.meta, &pr.meta); } x }
            None => {
                let pr = res_proto(r.kind).or_else(|| (r.kind == ResKind::Cost).then(|| res_proto(ResKind::Material)).flatten())
                    .or_else(|| res_proto(ResKind::Work)).or_else(|| rtab.recs.iter().find(|x| x.uid.is_some_and(|u| u > 0)))
                    .ok_or_else(|| unusable("The template has no resource to start new resources from."))?;
                let mut x = pr.clone(); x.var.clear(); x
            }
        };
        if res_proto(r.kind).is_none() || (own.is_some() && template_kinds.get(&r.uid) != Some(&r.kind)) {
            set_bit(&mut rec.meta, wbit, r.kind == ResKind::Work);
            set_bit(&mut rec.meta2, COST_RES_BIT, r.kind == ResKind::Cost);
        }
        rec.uid = Some(uid);
        let (w, aw, c, ac, peak) = rwork.get(&r.uid).copied().unwrap_or_default();
        use FVal::*;
        rec_put_all(&rlay, &mut rec, &[
            (R_UID, I32(uid)), (R_ID, I32(i as i32 + 1)), (R_MAX_UNITS, F64(r.max_units * 10000.0)), (R_RATE, F64(r.rate)),
            (R_COST_PER_USE, F64(r.cost_per_use * 100.0)), (R_GUID, Bytes(&rguid[&r.uid])), (R_CALENDAR_GUID, Bytes(&rguid[&r.uid])), (R_SEQUENCE, F64(i as f64 + 2.0)),
        ]);
        if own.is_none() || res_dirty.contains(&r.uid) {
            rec_put_all(&rlay, &mut rec, &[
                (R_WORK, F64(w * 1000.0)), (R_REGULAR_WORK, F64(w * 1000.0)), (R_ACTUAL_WORK, F64(aw * 1000.0)), (R_REMAINING_WORK, F64((w - aw) * 1000.0)),
                (R_COST, F64(c * 100.0)), (R_ACTUAL_COST, F64(ac * 100.0)), (R_REMAINING_COST, F64((c - ac) * 100.0)), (R_PEAK, F64(peak * 10000.0)),
            ]);
        }
        for (field, v) in [(R_NAME, &r.name), (R_INITIALS, &r.initials), (R_GROUP, &r.group)] {
            if v.is_empty() { rec.var.remove(&field); } else { rec.var.insert(field, utf16_bytes(v)); }
        }
        out_res.push(rec);
    }
    write_table(&mut f, &rtab, &out_res, 0x0C40)?;

    // Calendars write
    let cguid: HashMap<u32, Guid> = p.calendars.iter().map(|c| {
        let g = keep.then(|| cal_by_uid.get(&(c.uid as i32)).and_then(|r| r.data2.get(0..16)).and_then(|b| <Guid>::try_from(b).ok()).filter(|g| g.iter().any(|&x| x != 0))).flatten();
        (c.uid, g.unwrap_or_else(new_guid))
    }).collect();
    let owner: HashMap<u32, u32> = p.resources.iter().filter_map(|r| r.calendar.map(|c| (c, r.uid))).collect();
    let (mut out_cal, mut used_cals, mut base_ord) = (vec![], p.calendars.iter().map(|c| c.uid as i32).collect::<HashSet<_>>(), 0u8);
    let write_cal_hdr = |r: &mut Rec, uid: i32, base: i32, resv: i32| {
        let fields = if app >= 15 { [base, resv, uid] } else { [uid, base, resv] };
        if r.data.len() < 12 { r.data.resize(12, 0); }
        for (k, v) in fields.into_iter().enumerate() { r.data[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes()); }
    };
    if res0.is_some() {
        if let Some(r0c) = ctab.recs.iter().find(|r| cal_f(r).2 == 0 && cal_f(r).1 > 0) {
            let mut r = r0c.clone();
            let (mut uid, base, _) = cal_f(&r);
            if used_cals.contains(&uid) { uid = used_cals.iter().max().copied().unwrap_or(0) + 1; }
            used_cals.insert(uid);
            let base = if p.calendars.iter().any(|c| c.uid as i32 == base && c.is_base()) { base } else { p.calendar_uid as i32 };
            write_cal_hdr(&mut r, uid, base, 0);
            if r.data2.len() >= 48 { r.data2[32..48].copy_from_slice(&cguid.get(&(base as u32)).copied().unwrap_or([0; 16])); }
            r.uid = Some(uid);
            out_cal.push(r);
        }
    }
    for c in &p.calendars {
        let (uid, derived, res) = (c.uid as i32, c.base.is_some_and(|b| p.calendar_by_uid(b).is_some_and(WorkCalendar::is_base)), owner.get(&c.uid).copied());
        let own = keep.then(|| cal_by_uid.get(&uid).copied()).flatten();
        let mut r = match own {
            Some(x) if (cal_f(x).1 > 0) == derived => x.clone(),
            _ => {
                let pr = if derived { derived_proto.or(base_proto) } else { base_proto.or(derived_proto) };
                let mut x = pr.ok_or_else(|| unusable("The template has no calendar to start new calendars from."))?.clone();
                x.var.clear(); x
            }
        };
        if !derived {
            base_ord = base_ord.saturating_add(1);
            if own.is_none() && r.meta.len() >= 10 { (r.meta[2], r.meta[9]) = (base_ord, base_ord - 1); }
        }
        r.uid = Some(uid);
        let (base, resv) = if derived { (c.base.unwrap() as i32, res.map_or(-1, |x| x as i32)) } else { (-1, -1) };
        write_cal_hdr(&mut r, uid, base, resv);
        if r.data2.len() < 48 { r.data2.resize(48, 0); }
        let g = if derived { res.and_then(|ru| rguid.get(&ru).copied()).unwrap_or(cguid[&c.uid]) } else { cguid[&c.uid] };
        let (g2, g3) = if derived { (g, cguid.get(&(base as u32)).copied().unwrap_or([0; 16])) } else { ([0; 16], [0; 16]) };
        r.data2[0..16].copy_from_slice(&g); r.data2[16..32].copy_from_slice(&g2); r.data2[32..48].copy_from_slice(&g3);
        if derived && res.is_some() { r.var.remove(&C_NAME); } else { r.var.insert(C_NAME, utf16_bytes(&c.name)); }
        r.var.insert(C_DATA, calendar_data(c));
        out_cal.push(r);
    }
    write_table(&mut f, &ctab, &out_cal, 0x0D40)?;

    // Assignments write
    let asg_proto = atab.recs.iter().find(|r| rec_i32(&alay, r, A_RES).is_some_and(|x| x >= 0));
    let mut next_asg = if keep { atab.recs.iter().filter_map(|r| r.uid).max().unwrap_or(0).max(0) + 1 } else { 1 };
    let (mut used_asg, mut out_asg) = (HashSet::new(), vec![]);
    for t in &p.tasks {
        for a in t.assignments.iter().filter(|a| res_of.contains_key(&a.res)) {
            let own = keep.then(|| asg_by_key.get(&(t.uid as i32, a.res as i32)).copied()).flatten();
            let same = own.is_some() && unchanged(t, a);
            let mut r = match own {
                Some(x) => { let mut x = x.clone(); if !same { x.var.clear(); } x }
                None => {
                    let mut x = asg_proto.ok_or_else(|| unusable("The template has no assignment to start new assignments from."))?.clone();
                    x.var.clear(); rec_put(&alay, &mut x, A_CREATED, FVal::Ts(Some(now))); x
                }
            };
            let uid = match own.and_then(|x| x.uid) { Some(u) if !used_asg.contains(&u) => u, _ => { let u = next_asg; next_asg += 1; u } };
            used_asg.insert(uid);
            r.uid = Some(uid);
            let (kind, w, pct, (c, ac)) = (res_of[&a.res].kind, asg_work(a), t.percent.min(100) as f64 / 100.0, asg_cost(t, a));
            let aguid = own.and_then(|x| rec_guid(&alay, x, A_GUID)).unwrap_or_else(new_guid);
            use FVal::*;
            rec_put_all(&alay, &mut r, &[(A_UID, I32(uid)), (A_TASK, I32(t.uid as i32)), (A_RES, I32(a.res as i32)), (A_GUID, Bytes(&aguid)), (A_TASK_GUID, Bytes(&tguid[&t.uid])), (A_RES_GUID, Bytes(&rguid[&a.res]))]);
            if !same {
                rec_put_all(&alay, &mut r, &[
                    (A_UNITS, F64(a.units * 10000.0)), (A_WORK, F64(if kind == ResKind::Material { a.units * 60_000.0 } else { w * 1000.0 })),
                    (A_REGULAR_WORK, F64(w * 1000.0)), (A_ACTUAL_WORK, F64(w * pct * 1000.0)), (A_REMAINING_WORK, F64(w * (1.0 - pct) * 1000.0)),
                    (A_COST, F64(c * 100.0)), (A_ACTUAL_COST, F64(ac * 100.0)), (A_REMAINING_COST, F64((c - ac) * 100.0)),
                    (A_START, Ts(Some(t.start))), (A_FINISH, Ts(Some(t.finish))), (A_ACTUAL_START, Ts(t.actual_start)),
                    (A_ACTUAL_FINISH, Ts(t.actual_finish)), (A_PERCENT_WORK, U16(t.percent.min(100) as u16)), (A_DELAY, I32(0)),
                ]);
                let elapsed = p.task_calendar(t).work_between(t.start, t.finish).max(0);
                let done = if t.percent >= 100 { elapsed } else { elapsed * t.percent as i64 / 100 };
                let per_day = if kind == ResKind::Work { a.units * p.minutes_per_day as f64 / 60.0 } else { 0.0 };
                r.var.insert(A_TIMEPHASED_REMAINING, timephased_remaining(w * (1.0 - pct), per_day, elapsed - done));
                if w * pct > 0.0 { r.var.insert(A_TIMEPHASED_ACTUAL, timephased_actual(w * pct, a.units, done)); }
                if !alay.has(A_CREATED) { r.var.insert(A_CREATED, timestamp_bytes(Some(now)).to_vec()); }
            }
            out_asg.push(r);
        }
    }
    write_table(&mut f, &atab, &out_asg, 0x0F40)?;

    // Links
    let ltab = read_table(&mut f, "TBkndCons", &|r| i32_at(&r.data, 0), &|_| false).map_err(unusable)?;
    let (old_v, new_v) = link_layout_votes(ltab.recs.iter().map(|r| r.data.as_slice()));
    let new_layout = if old_v + new_v > 0 { new_v > old_v } else { app >= 15 };
    let link_by_key: HashMap<(i32, i32), &Rec> = ltab.recs.iter().filter_map(|r| Some(((i32_at(&r.data, 4)?, i32_at(&r.data, 8)?), r))).collect();
    let link_proto = ltab.recs.iter().find(|r| r.data.len() >= 20).cloned().unwrap_or_else(|| Rec {
        meta: vec![0, 0, 0, 0, 0, 0, 0, 0, 0xF9, 0], data: vec![0; 20], meta2: vec![0, 0, 0, 0, 0, 0, 0, 0, 7], data2: vec![0; 48], ..Default::default()
    });
    let mut next_link = if keep { ltab.recs.iter().filter_map(|r| r.uid).max().unwrap_or(0).max(0) + 1 } else { 1 };
    let (mut used_link, mut out_links) = (HashSet::new(), vec![]);
    for t in &p.tasks {
        for l in t.preds.iter().filter(|l| idx.contains_key(&l.pred)) {
            let own = keep.then(|| link_by_key.get(&(l.pred as i32, t.uid as i32)).copied()).flatten();
            let mut r = own.cloned().unwrap_or_else(|| link_proto.clone());
            let uid = match own.and_then(|x| x.uid) { Some(u) if !used_link.contains(&u) => u, _ => { let u = next_link; next_link += 1; u } };
            used_link.insert(uid);
            r.uid = Some(uid);
            if r.data.len() < 20 { r.data.resize(20, 0); }
            r.data[0..4].copy_from_slice(&uid.to_le_bytes());
            r.data[4..8].copy_from_slice(&(l.pred as i32).to_le_bytes());
            r.data[8..12].copy_from_slice(&(t.uid as i32).to_le_bytes());
            r.data[12..14].copy_from_slice(&(l.kind.to_ms() as u16).to_le_bytes());
            let (units, lag) = (if l.lag % p.minutes_per_day.max(1) == 0 { UNIT_DAYS } else { UNIT_HOURS }, tenths_i32(l.lag));
            if new_layout { r.data[14..18].copy_from_slice(&lag.to_le_bytes()); r.data[18..20].copy_from_slice(&units.to_le_bytes()); }
            else { r.data[14..16].copy_from_slice(&units.to_le_bytes()); r.data[16..20].copy_from_slice(&lag.to_le_bytes()); }
            if r.data2.len() < 48 { r.data2.resize(48, 0); }
            let lg = own.and_then(|x| x.data2.get(0..16)).and_then(|b| <Guid>::try_from(b).ok()).filter(|g| g.iter().any(|&x| x != 0)).unwrap_or_else(new_guid);
            r.data2[0..16].copy_from_slice(&lg); r.data2[16..32].copy_from_slice(&tguid[&l.pred]); r.data2[32..48].copy_from_slice(&tguid[&t.uid]);
            out_links.push(r);
        }
    }
    write_table(&mut f, &ltab, &out_links, 0x0E40)?;

    // Project Props & SummaryInformation
    let p_start = pcal.next_start(p.start.and_hms_opt(0, 0, 0).unwrap());
    let p_finish = p.tasks.iter().map(|t| t.finish).max().unwrap_or(p_start).max(p_start);
    let cal_name = p.calendar_by_uid(p.calendar_uid).map_or("Standard", |c| c.name.as_str());
    let mut changes = HashMap::from([
        (P_START, timestamp_bytes(Some(p_start)).to_vec()), (P_FINISH, timestamp_bytes(Some(p_finish)).to_vec()),
        (P_CALENDAR_NAME, prop_text(cal_name)), (P_MINUTES_PER_DAY, (p.minutes_per_day as i32).to_le_bytes().to_vec()),
        (P_MINUTES_PER_WEEK, (p.minutes_per_week as i32).to_le_bytes().to_vec()), (P_DAYS_PER_MONTH, (p.days_per_month as u16).to_le_bytes().to_vec()),
        (P_CURRENCY_SYMBOL, prop_text(&p.currency)), (P_STATUS_DATE, timestamp_bytes(p.status_date.and_then(|d| d.and_hms_opt(17, 0, 0))).to_vec()),
        (P_MANAGER, prop_text(&p.manager)), (P_TITLE, prop_text(&p.name)),
    ]);
    if !keep {
        changes.extend([(P_AUTHOR, prop_text("")), (P_COMPANY, prop_text("")), (P_GUID, new_guid().to_vec())]);
        if let Some(code) = currency_code(&p.currency) { changes.insert(P_CURRENCY_CODE, prop_text(code)); }
    }
    f.write("Props", &edit_props(&props_raw, &changes, None))?;
    if !keep {
        if let Some(b) = f.read_root("/Props14") {
            let mut ch = HashMap::new();
            if parse_props(&b).contains_key(&P14_PATH) { ch.insert(P14_PATH, prop_text(&p.name)); }
            let edited = edit_props(&b, &ch, None);
            let end = u32_at(&edited, 0).map_or(edited.len(), |v| v as usize + 4);
            let trailer = edited.get(end..).filter(|t| t.len() >= 12).map(|t| saved_by_trailer(t, &p.manager));
            f.write_root("/Props14", &edit_props(&b, &ch, trailer.as_deref()))?;
        }
        let si = property_set(FMTID_SI, &[(1, PropValue::I2(1252)), (2, PropValue::Text(&p.name)), (4, PropValue::Text(&p.manager)), (18, PropValue::Text("Microsoft Project"))]);
        f.write_root("/\u{5}SummaryInformation", &si)?;
        f.write_root("/\u{5}DocumentSummaryInformation", &property_set(FMTID_DSI, &[(1, PropValue::I2(1252))]))?;
    }
    Ok(f.into_bytes()?)
}

fn timephased_remaining(work: f64, per_day: f64, elapsed: i64) -> Vec<u8> {
    let mut b = vec![0u8; 72];
    b[2..4].copy_from_slice(&0x20u16.to_le_bytes()); b[4..6].copy_from_slice(&0x2Cu16.to_le_bytes());
    b[8..16].copy_from_slice(&(per_day * 20000.0).to_le_bytes()); b[16..24].copy_from_slice(&(work * 1000.0).to_le_bytes());
    b[24..28].copy_from_slice(&((elapsed * 80).clamp(0, u32::MAX as i64) as u32).to_le_bytes()); b[32..36].copy_from_slice(&1u32.to_le_bytes());
    b
}

fn timephased_actual(work: f64, units: f64, elapsed: i64) -> Vec<u8> {
    let el = ((elapsed * 80).clamp(0, u32::MAX as i64) as u32).to_le_bytes();
    let mut b = vec![0u8; 76];
    b[0..2].copy_from_slice(&1u16.to_le_bytes()); b[2..4].copy_from_slice(&0x18u16.to_le_bytes()); b[4..6].copy_from_slice(&0x24u16.to_le_bytes());
    b[8..16].copy_from_slice(&(units * 10000.0).to_le_bytes()); b[16..24].copy_from_slice(&(work * 1000.0).to_le_bytes()); b[24..28].copy_from_slice(&el);
    for at in [36usize, 56] {
        b[at..at + 8].copy_from_slice(&(work * 1000.0).to_le_bytes());
        b[at + 8..at + 16].copy_from_slice(&(units * 10000.0).to_le_bytes());
        b[at + 16..at + 20].copy_from_slice(&el);
    }
    b
}

fn calendar_data(c: &WorkCalendar) -> Vec<u8> {
    let mut d = vec![0u8; 420];
    let write_day = |d: &mut [u8], at: usize, periods: Option<&Periods>| match periods {
        None => d[at..at + 2].copy_from_slice(&1u16.to_le_bytes()),
        Some(ps) => {
            let n = ps.len().min(5);
            d[at + 2..at + 4].copy_from_slice(&(n as u16).to_le_bytes());
            let mut total = 0u32;
            for (k, &(s, e)) in ps.iter().take(5).enumerate() {
                let len = (e as u32).saturating_sub(s as u32) * 10;
                total += len;
                d[at + 8 + 2 * k..at + 10 + 2 * k].copy_from_slice(&(s * 10).to_le_bytes());
                d[at + 20 + 4 * k..at + 24 + 4 * k].copy_from_slice(&len.to_le_bytes());
                d[at + 40 + 4 * k..at + 44 + 4 * k].copy_from_slice(&total.to_le_bytes());
            }
            d[at + 4..at + 8].copy_from_slice(&total.to_le_bytes());
        }
    };
    for (k, w) in c.week.iter().enumerate() { write_day(&mut d, k * 60, w.as_ref()); }
    let mut ex: Vec<_> = c.exceptions.iter().collect();
    ex.sort_by_key(|e| e.from);
    d.extend((ex.len() as u16).to_le_bytes()); d.extend([0, 0]);
    for (k, e) in ex.iter().enumerate() {
        let mut b = vec![0u8; 92];
        b[0..2].copy_from_slice(&day_number(e.from).to_le_bytes());
        b[2..4].copy_from_slice(&day_number(e.to).to_le_bytes());
        b[4..6].copy_from_slice(&(((e.to - e.from).num_days() + 1).clamp(1, 65535) as u16).to_le_bytes());
        write_day(&mut b, 12, Some(&e.periods));
        b[72..74].copy_from_slice(&1u16.to_le_bytes());
        b[80..84].copy_from_slice(&(k as u32 + 1).to_le_bytes());
        let mut name = utf16_bytes(&e.name);
        b[88..92].copy_from_slice(&(name.len() as u32).to_le_bytes());
        d.extend(b);
        while name.len() % 4 != 0 { name.push(0); }
        d.extend(name);
    }
    d.extend([0; 4]);
    d
}

fn stored_field_name(name: &str) -> Option<String> {
    let s: String = name.trim().chars().take(MAX_FIELD_NAME_CHARS).collect();
    let s = s.trim_end();
    (!s.is_empty()).then(|| s.to_string())
}

fn with_field_names<'a>(old: &[u8], names: impl Iterator<Item = (u32, &'a str)>) -> Option<Vec<u8>> {
    let (end, count) = ((4 + u32_at(old, 4)? as usize).min(old.len()), u32_at(old, 8)? as usize);
    let (ends, mut fields, mut total) = (text_ends(old, end), BTreeMap::new(), 0usize);
    for k in 0..count {
        let (id, start) = (u32_at(old, 12 + k * 8)?, (u32_at(old, 16 + k * 8)? as usize).checked_add(4)?);
        let stop = ends.get(start).map_or(start, |&e| e as usize);
        total += stop.saturating_sub(start);
        if total > end { return None; }
        fields.insert(id, old.get(start..stop)?.to_vec());
    }
    let before = fields.clone();
    for (id, name) in names { fields.insert(id, name.encode_utf16().flat_map(u16::to_le_bytes).collect()); }
    if fields == before { return Some(old.to_vec()); }
    let (first, mut head, mut text) = (8 + 8 * fields.len(), vec![], vec![]);
    for (id, name) in &fields {
        head.extend(id.to_le_bytes()); head.extend(((first + text.len()) as u32).to_le_bytes());
        text.extend(name); text.extend([0, 0]);
    }
    let len = (first + text.len()) as u32;
    Some([len.to_le_bytes().as_slice(), &len.to_le_bytes(), &(fields.len() as u32).to_le_bytes(), &head, &text, &old[end..]].concat())
}

fn check(bytes: &[u8], p: &Project) -> Result<(), String> {
    let back = crate::mpp::read_mpp_bytes(bytes.to_vec(), &p.name).map_err(|e| format!("The new file didn't read back ({e}), so it wasn't saved."))?;
    let mut problems = vec![];
    if back.tasks.len() != p.tasks.len() {
        problems.push(format!("{} tasks instead of {}", back.tasks.len(), p.tasks.len()));
    } else {
        for (x, y) in back.tasks.iter().zip(&p.tasks) {
            let links = |t: &Task| { let mut v: Vec<_> = t.preds.iter().map(|l| (l.pred, l.kind.to_ms(), l.lag)).collect(); v.sort(); v };
            let asg = |t: &Task| { let mut v: Vec<_> = t.assignments.iter().map(|a| (a.res, (a.units * 1000.0).round() as i64, a.work)).collect(); v.sort(); v };
            let what: Vec<&str> = [
                ("unique id", x.uid != y.uid), ("name", x.name != y.name), ("outline level", x.level != y.level),
                ("duration", x.duration != y.duration), ("% complete", x.percent != y.percent),
                ("constraint", x.constraint_type != y.constraint_type || (y.constraint_type.needs_date() && x.constraint != y.constraint)),
                ("deadline", x.deadline != y.deadline), ("priority", x.priority != y.priority),
                ("actual dates", !y.summary && (x.actual_start != y.actual_start || x.actual_finish != y.actual_finish)),
                ("links", links(x) != links(y)), ("assignments", asg(x) != asg(y)),
                ("milestone", !y.summary && x.is_milestone() != y.is_milestone()), ("notes", x.notes.trim() != y.notes.trim()),
            ].into_iter().filter_map(|(w, bad)| bad.then_some(w)).collect();
            if !what.is_empty() { problems.push(format!("task {} ({})", y.name, what.join(", "))); }
        }
    }
    if back.resources.len() != p.resources.len() || back.resources.iter().zip(&p.resources).any(|(x, y)| x.uid != y.uid || x.name != y.name || x.kind != y.kind || (x.rate - y.rate).abs() > 1e-6 || (x.max_units - y.max_units).abs() > 1e-6) {
        problems.push("resources".into());
    }
    let cal_sig = |q: &Project| {
        let mut v: Vec<_> = q.calendars.iter().map(|c| (c.name.clone(), c.base, c.week.to_vec(), c.exceptions.iter().map(|e| (e.from, e.to, e.periods.clone())).collect::<Vec<_>>())).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    if cal_sig(&back) != cal_sig(p) { problems.push("calendars".into()); }
    let columns = |q: &Project| {
        let mut v: Vec<_> = q.custom_fields.iter().enumerate().filter(|(_, c)| c.field_id >> 16 == 0x0B40).map(|(k, c)| {
            let vals: Vec<String> = q.tasks.iter().map(|t| {
                let s = t.custom.get(k).map(|s| s.trim()).unwrap_or("");
                match s.trim_end_matches('%').replace(',', ".").parse::<f64>() { Ok(x) if c.numeric => fmt_custom_number(x), _ => s.to_string() }
            }).collect();
            (c.field_id, stored_field_name(&c.name).unwrap_or_default(), vals)
        }).filter(|(_, _, vals)| vals.iter().any(|s| !s.is_empty())).collect();
        v.sort();
        v
    };
    if columns(&back) != columns(p) { problems.push("custom columns".into()); }
    if problems.is_empty() { Ok(()) } else { Err(format!("The new file didn't read back the same as the plan ({}), so it wasn't saved.", problems.join("; "))) }
}

pub fn make_seed(base: &[u8], donor: &[u8]) -> Result<Vec<u8>, String> {
    let dp = crate::mpp::read_mpp_bytes(donor.to_vec(), "donor")?;
    let sum_uid = dp.tasks.iter().find(|t| t.summary).map(|t| t.uid as i32).ok_or("The donor file has no summary task.")?;
    let open = |b: &[u8]| -> Result<(MppFile, FieldMap), String> {
        let mut f = MppFile::open_114(b.to_vec(), "not a Project 2010 file")?;
        let props = parse_props(&f.read("Props").unwrap_or_default());
        let lay = FIELD_MAP_TASK.iter().rev().find_map(|k| props.get(k)).map(|b| FieldMap::parse(b, 0x0B40)).ok_or("no task layout")?;
        Ok((f, lay))
    };
    let (mut df, dlay) = open(donor)?;
    let dt = read_table(&mut df, "TBkndTask", &|r| rec_i32(&dlay, r, T_UID), &|r| u32_at(&r.meta, 0).is_some_and(|m| m & 2 != 0))?;
    let mut sum = dt.recs.iter().find(|r| r.uid == Some(sum_uid)).cloned().ok_or("The donor's summary task wasn't found.")?;
    let (mut bf, blay) = open(base)?;
    let bt = read_table(&mut bf, "TBkndTask", &|r| rec_i32(&blay, r, T_UID), &|r| u32_at(&r.meta, 0).is_some_and(|m| m & 2 != 0))?;
    let uid = bt.recs.iter().filter_map(|r| r.uid).max().unwrap_or(0) + 1;
    sum.uid = Some(uid);
    sum.var.retain(|k, _| KEEP_BASELINE_KEYS.contains(k));
    sum.var.insert(T_NAME, utf16_bytes("Summary"));
    rec_put_all(&blay, &mut sum, &[(T_UID, FVal::I32(uid)), (T_ID, FVal::I32(bt.recs.len() as i32)), (T_OUTLINE_LEVEL, FVal::U16(1)), (T_PARENT, FVal::I32(0))]);
    let mut recs = bt.recs.clone();
    recs.push(sum);
    write_table(&mut bf, &bt, &recs, 0x0B40)?;
    let merged = bf.into_bytes()?;
    let mut tp = crate::mpp::read_mpp_bytes(merged.clone(), "seed")?;
    for t in &mut tp.tasks { t.summary = t.uid as i32 == uid; }
    if !tp.tasks.iter().any(|t| t.summary) { return Err("The summary task didn't carry over.".into()); }
    let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2025, 1, 6).unwrap());
    p.resources = vec![Resource::new(1, "Work"), Resource { kind: ResKind::Material, ..Resource::new(2, "Material") }];
    p.next_res_uid = 3;
    p.tasks = vec![
        Task::new(1, "Summary", 0),
        Task { level: 2, assignments: vec![Assignment::new(1, 1.0, p.minutes_per_day)], ..Task::new(2, "Task", p.minutes_per_day) },
        Task { level: 2, milestone: true, preds: vec![Link { pred: 2, kind: LinkType::FS, lag: 0 }], ..Task::new(3, "Milestone", 0) },
    ];
    p.next_uid = 4;
    p.ensure_resource_calendar(1); p.after_load(); p.schedule();
    build_mpp(Template::Fresh(&merged, &tp), &p).map_err(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpp::read_mpp_bytes;

    fn day() -> NaiveDate { NaiveDate::from_ymd_opt(2026, 3, 2).unwrap() }

    #[test]
    fn new_project_reads_back() {
        let p = Project::sample(day());
        let q = read_mpp_bytes(build_mpp(Template::Seed, &p).unwrap(), "new").unwrap();
        assert_eq!((q.tasks.len(), q.resources.len()), (p.tasks.len(), p.resources.len()));
        for (a, b) in q.tasks.iter().zip(&p.tasks) {
            assert_eq!((a.uid, &a.name, a.level, a.start, a.finish, a.preds.len()), (b.uid, &b.name, b.level, b.start, b.finish, b.preds.len()), "{}", b.name);
        }
    }

    #[test]
    fn edited_file_keeps_untouched_records() {
        let first = build_mpp(Template::Seed, &Project::sample(day())).unwrap();
        let tp = read_mpp_bytes(first.clone(), "first").unwrap();
        let mut q = tp.clone();
        let uid = q.alloc_uid();
        q.tasks.push(Task { level: q.tasks.last().unwrap().level, ..Task::new(uid, "Added", q.minutes_per_day) });
        let gone = q.tasks.iter().position(|t| !t.summary).unwrap();
        q.delete_rows(&[gone]); q.normalize_levels(); q.schedule();
        let r = read_mpp_bytes(build_mpp(Template::Original(&first, &tp), &q).unwrap(), "second").unwrap();
        assert!(r.tasks.len() == q.tasks.len() && r.tasks.last().unwrap().name == "Added" && r.tasks.iter().all(|t| t.uid != tp.tasks[gone].uid));
    }

    #[test]
    fn typed_custom_fields_and_manual_tasks_read_back() {
        let mut p = Project::sample(day());
        p.custom_fields = ["Cost4", "Date2", "Finish6", "Duration8", "Flag1", "Flag15", "Number7", "Text12"].into_iter().map(|n| CustomField {
            name: format!("My {n}"), field: n.into(), field_id: 0x0B40_0000 + task_field_id(n).unwrap() as u32,
            numeric: matches!(CustomKind::of_field(n), Some(CustomKind::Number | CustomKind::Cost)),
        }).collect();
        let row = p.tasks.iter().position(|t| !t.summary).unwrap();
        for (k, v) in ["1,250.75", "2026-04-01 10:15", "3 Apr 2026", "1.5 days", "yes", "Yes", "42.5", "Hello"].iter().enumerate() {
            let v = p.custom_input(k, v).unwrap(); p.set_custom_value(row, k, v);
        }
        p.tasks[row].mode = TaskMode::Manual; p.schedule();
        let (start, finish) = (p.tasks[row].start, p.tasks[row].finish);
        let names: Vec<String> = p.custom_fields.iter().map(|c| c.name.clone()).collect();
        let values = |q: &Project| names.iter().map(|n| q.custom_fields.iter().position(|c| &c.name == n).map_or(String::new(), |k| q.custom_value(row, k).to_string())).collect::<Vec<_>>();
        let set = |q: &mut Project, k: usize, v: &str| { let at = q.custom_fields.iter().position(|c| c.name == names[k]).unwrap(); let v = q.custom_input(at, v).unwrap(); q.set_custom_value(row, at, v); };
        assert_eq!(values(&p), ["1250.75", "2026-04-01 10:15", "2026-04-03 17:00", "1.5 days", "Yes", "Yes", "42.5", "Hello"]);
        let first = build_mpp(Template::Seed, &p).unwrap();
        let q = read_mpp_bytes(first.clone(), "first").unwrap();
        assert_eq!(values(&q), values(&p));
        assert!(p.custom_fields.iter().all(|c| q.custom_fields.iter().any(|d| d.name == c.name && d.kind() == c.kind())));
        assert_eq!((q.tasks[row].mode, q.tasks[row].start, q.tasks[row].finish), (TaskMode::Manual, start, finish));
        let mut e = q.clone();
        for (k, v) in ["$99", "5 Apr 2026 9:00", "", "90 mins", "Yes", "Yes", "0", "Bye"].iter().enumerate() { set(&mut e, k, v); }
        assert!(crate::mppwrite::unsupported_changes(&q, &e).is_empty());
        let r = read_mpp_bytes(crate::mppwrite::write_mpp_bytes(first.clone(), &q, &e).unwrap().0, "second").unwrap();
        assert_eq!(values(&r), ["99", "2026-04-05 09:00", "", "1.5 hrs", "Yes", "Yes", "0", "Bye"]);
        let mut f = q.clone();
        set(&mut f, 4, "no");
        assert!(!crate::mppwrite::unsupported_changes(&q, &f).is_empty());
        let r = read_mpp_bytes(build_mpp(Template::Original(&first, &q), &f).unwrap(), "third").unwrap();
        assert_eq!((&values(&r)[4..6], r.tasks[row].start, r.tasks[row].finish), (&["", "Yes"].map(String::from)[..], start, finish));
    }

    #[test]
    fn cost_resources_read_back() {
        let mut p = Project::sample(day());
        let c = Resource { kind: ResKind::Cost, cost_per_use: 250.0, ..Resource::new(p.next_res_uid, "Travel") };
        p.next_res_uid += 1; p.resources.push(c.clone());
        let leaf = p.tasks.iter().position(|t| !t.summary).unwrap();
        p.tasks[leaf].assignments.push(Assignment::new(c.uid, 1.0, 0));
        p.schedule();
        let first = build_mpp(Template::Seed, &p).unwrap();
        let q = read_mpp_bytes(first.clone(), "x").unwrap();
        let kinds = |q: &Project| q.resources.iter().map(|r| (r.uid, r.kind)).collect::<Vec<_>>();
        assert_eq!(kinds(&q), kinds(&p));
        let mut e = q.clone();
        let w = e.resources.iter().position(|r| r.kind == ResKind::Work).unwrap();
        e.resources[w].kind = ResKind::Cost;
        let k = e.resources.iter().position(|r| r.uid == c.uid).unwrap();
        e.resources[k].kind = ResKind::Material;
        for t in &mut e.tasks { t.assignments.retain(|a| a.res != e.resources[w].uid && a.res != c.uid); }
        e.schedule();
        assert_eq!(kinds(&read_mpp_bytes(build_mpp(Template::Original(&first, &q), &e).unwrap(), "y").unwrap()), kinds(&e));
    }

    #[test]
    fn custom_flags_survive_a_task_becoming_a_summary() {
        let mut p = Project::sample(day());
        p.custom_fields = vec![CustomField { name: "Checked".into(), field: "Flag3".into(), field_id: 0x0B40_0000 + task_field_id("Flag3").unwrap() as u32, numeric: false }];
        let row = p.tasks.iter().position(|t| !t.summary && p.tasks.iter().all(|x| x.level <= t.level)).unwrap();
        let v = p.custom_input(0, "yes").unwrap(); p.set_custom_value(row, 0, v); p.schedule();
        let first = build_mpp(Template::Seed, &p).unwrap();
        let q = read_mpp_bytes(first.clone(), "x").unwrap();
        assert_eq!(q.custom_value(row, 0), "Yes");
        let mut e = q.clone();
        let uid = e.alloc_uid();
        e.tasks.insert(row + 1, Task { level: e.tasks[row].level + 1, ..Task::new(uid, "Child", e.minutes_per_day) });
        e.normalize_levels(); e.schedule();
        assert!(e.tasks[row].summary);
        assert_eq!(read_mpp_bytes(build_mpp(Template::Original(&first, &q), &e).unwrap(), "y").unwrap().custom_value(row, 0), "Yes");
    }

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
        let (n, text) = (100_000usize, std::iter::repeat_n([65u8, 0], 200_000).flatten().collect::<Vec<_>>());
        let len = (8 + 8 * n + text.len()) as u32;
        let mut old = [len, len, n as u32].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>();
        for k in 0..n { old.extend([0x0B40_0000u32 + k as u32, (8 + 8 * n) as u32].into_iter().flat_map(u32::to_le_bytes)); }
        old.extend(text);
        let t = std::time::Instant::now();
        assert!(with_field_names(&old, [(0x0B40_0001, "Name")].into_iter()).is_none() && t.elapsed().as_secs() < 5);
        let mut ok = [20u32, 20, 1, 0x0B40_0001, 16].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>();
        ok.extend([65, 0, 0, 0]);
        assert_eq!(crate::mpp::u32_at(&with_field_names(&ok, [(0x0B40_0002, "B")].into_iter()).unwrap(), 8), Some(2));
    }
}
