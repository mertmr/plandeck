//! MPX 4.0 files (Microsoft Project 4.0 to 98), read and written the way MPXJ and Microsoft Project do.
//! Records: 10 currency, 11 defaults, 12 date/time, 20/25/26 base calendars, 30 project header,
//! 40/41 resource fields, 50 resources (55/56/57 calendars), 60/61 task fields, 70 tasks (71 notes), 75 assignments.

use crate::calendar::{at, normalize, standard_day};
use crate::model::*;
use crate::xmlio::{MAX_SPAN, span};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use std::collections::{BTreeMap, HashMap, HashSet};

const PRIORITIES: [&str; 10] = ["Lowest", "Very Low", "Lower", "Low", "Medium", "High", "Higher", "Very High", "Highest", "Do Not Level"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const TASK_BASE: &[(u32, &str)] = &[
    (1, "Name"), (2, "WBS"), (3, "Outline Level"), (20, "Work"), (30, "Cost"), (40, "Duration"),
    (41, "Baseline Duration"), (42, "Actual Duration"), (43, "Remaining Duration"), (44, "% Complete"),
    (50, "Start"), (51, "Finish"), (56, "Baseline Start"), (57, "Baseline Finish"),
    (58, "Actual Start"), (59, "Actual Finish"), (68, "Constraint Date"), (70, "Predecessors"),
    (74, "Unique ID Predecessors"), (80, "Fixed"), (81, "Milestone"), (82, "Critical"), (90, "ID"),
    (91, "Constraint Type"), (95, "Priority"), (98, "Unique ID"), (99, "Outline Number"), (120, "Summary"),
];
const RES_FIELDS: &[(u32, &str)] = &[
    (1, "Name"), (2, "Initials"), (3, "Group"), (40, "ID"), (41, "Max Units"),
    (42, "Standard Rate"), (44, "Cost Per Use"), (49, "Unique ID"),
];

fn custom_field_name(id: u32) -> Option<String> {
    match id { 4..=13 => Some(format!("Text{}", id - 3)), 140..=144 => Some(format!("Number{}", id - 139)), _ => None }
}
fn task_fields() -> Vec<(u32, String)> {
    let mut out: Vec<_> = TASK_BASE.iter().map(|&(n, s)| (n, s.into()))
        .chain((4..=13).chain(140..=144).map(|n| (n, custom_field_name(n).unwrap()))).collect();
    out.sort_by_key(|f| f.0);
    out
}

/// Windows-1252 bytes 0x80..=0x9F (0xA0..=0xFF are the same as Unicode).
pub(crate) const CP1252: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
/// Bytes 0x80..=0xFF of the other code pages an MPX header can name.
pub(crate) const CP1251: &str = "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–—\u{98}™љ›њќћџ\u{a0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{ad}®Ї°±Ііґµ¶·ё№є»јЅѕїАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя";
const CP437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
const CP850: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u{ad}±‗¾¶§÷¸°¨·¹³²■\u{a0}";
const MAC_ROMAN: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

fn high_chars(cp: &str) -> Option<Vec<char>> {
    Some(match cp {
        "ANSI" => CP1252.chars().chain((0xA0u8..=0xFF).map(char::from)).collect(),
        "RU" => CP1251.chars().collect(), "437" => CP437.chars().collect(),
        "850" => CP850.chars().collect(), "MAC" => MAC_ROMAN.chars().collect(), _ => return None,
    })
}
fn decode_with(data: &[u8], cp: &str) -> String {
    let high = high_chars(cp).or_else(|| high_chars("ANSI")).unwrap_or_default();
    data.iter().map(|&b| if b < 0x80 { b as char } else { high[(b - 0x80) as usize] }).collect()
}
fn decode(data: &[u8]) -> String {
    if data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]) { return crate::files::decode_text(data); }
    if let Some(rest) = data.strip_prefix(b"\xEF\xBB\xBF") { return String::from_utf8_lossy(rest).into_owned(); }
    if let Ok(s) = std::str::from_utf8(data) { return s.to_string(); }
    let from = data.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(0);
    let first: Vec<u8> = data[from..].iter().take_while(|&&b| b != b'\r' && b != b'\n').copied().collect();
    let cp = first.get(3).and_then(|&d| first.split(|&b| b == d).nth(3)).map(|f| String::from_utf8_lossy(f).trim().to_uppercase()).unwrap_or_default();
    decode_with(data, &cp)
}
/// Text of Windows-1252 bytes, the code page Excel's "CSV (Comma delimited)" uses on Windows.
pub fn decode_1252(data: &[u8]) -> String { decode_with(data, "ANSI") }

fn encode(s: &str, cp: &str) -> Result<Vec<u8>, Vec<char>> {
    let high: HashMap<char, u8> = high_chars(cp).unwrap_or_default().into_iter().enumerate().map(|(i, c)| (c, 0x80 + i as u8)).collect();
    let (mut out, mut missing) = (Vec::with_capacity(s.len()), vec![]);
    for c in s.chars() {
        if c.is_ascii() { out.push(c as u8); }
        else if let Some(&b) = high.get(&c) { out.push(b); }
        else if !missing.contains(&c) { missing.push(c); }
    }
    if missing.is_empty() { Ok(out) } else { Err(missing) }
}

fn split_record(line: &str, delim: char) -> Vec<String> {
    let (mut out, mut buf, mut quoted, mut chars) = (vec![], String::new(), false, line.chars().peekable());
    while let Some(c) = chars.next() {
        if c == '"' {
            if !quoted && buf.trim().is_empty() { buf.clear(); quoted = true; }
            else if quoted { if chars.peek() == Some(&'"') { chars.next(); buf.push('"'); } else { quoted = false; } }
            else { buf.push(c); }
        } else if c == delim && !quoted { out.push(std::mem::take(&mut buf)); } else { buf.push(c); }
    }
    out.push(buf);
    out.into_iter().map(|f| f.replace('\u{7f}', "\n")).collect()
}

enum Dur { Min(i64), Pct(f64) }
struct Fmt { order: u8, date_sep: char, time_sep: char, dec: char, am: String, pm: String, base_year: i32, year: i32, mpd: i64, mpw: i64 }

impl Fmt {
    fn num(&self, s: &str) -> Option<f64> {
        let (s, mut t) = (s.trim(), String::new());
        let chars: Vec<char> = s.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            if c.is_ascii_digit() { t.push(c); }
            else if c == self.dec && !t.contains('.') && (!t.is_empty() || (chars.get(i + 1).is_some_and(char::is_ascii_digit) && !i.checked_sub(1).and_then(|j| chars.get(j)).is_some_and(|p| p.is_alphabetic()))) { t.push('.'); }
        }
        let v: f64 = t.parse().ok().filter(|v: &f64| v.is_finite())?;
        Some(if s.contains('-') || s.starts_with('(') { -v } else { v })
    }
    fn int(&self, s: &str) -> Option<i64> { s.trim().parse::<i64>().ok().or_else(|| self.num(s).map(|v| v.round() as i64)) }
    fn units(&self, s: &str) -> Option<f64> { self.num(s).map(|v| if s.contains('%') { v / 100.0 } else { v }) }
    fn minutes(&self, s: &str) -> Option<i64> { match self.dur(s)? { Dur::Min(m) => Some(m), Dur::Pct(_) => None } }
    fn unit_minutes(&self, u: &str, elapsed: bool) -> Option<f64> {
        Some(match u {
            "m" | "min" | "mins" | "minute" | "minutes" => 1.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 60.0,
            "d" | "dy" | "day" | "days" => if elapsed { 1440.0 } else { self.mpd as f64 },
            "w" | "wk" | "wks" | "week" | "weeks" => if elapsed { 10080.0 } else { self.mpw as f64 },
            "mo" | "mon" | "mons" | "month" | "months" => if elapsed { 30.0 * 1440.0 } else { self.mpd as f64 * 20.0 },
            "y" | "yr" | "yrs" | "year" | "years" => if elapsed { 365.0 * 1440.0 } else { self.mpw as f64 * 52.0 },
            _ => return None,
        })
    }
    fn rate(&self, s: &str) -> Option<f64> {
        let (v, u) = match s.rsplit_once('/') { Some((v, u)) => (self.num(v)?, u.trim().to_lowercase()), None => (self.num(s)?, "h".into()) };
        Some(v / (self.unit_minutes(&u, false).unwrap_or(60.0) / 60.0))
    }
    fn dur(&self, s: &str) -> Option<Dur> {
        let s = s.trim().trim_end_matches('?').trim();
        let split = s.find(|c: char| !(c.is_ascii_digit() || c == self.dec || matches!(c, '-' | '+' | ' '))).unwrap_or(s.len());
        let (v, unit) = (self.num(&s[..split])?, s[split..].trim().to_lowercase());
        let (elapsed, u) = match unit.strip_prefix('e') { Some(u) if !u.is_empty() => (true, u), _ => (false, unit.as_str()) };
        if u == "%" { return Some(Dur::Pct(v)); }
        let min = v * self.unit_minutes(if u.is_empty() { "d" } else { u }, elapsed)?;
        Some(Dur::Min(span(if elapsed { min * self.mpw as f64 / 10080.0 } else { min })))
    }
    fn time(&self, s: &str) -> Option<u16> {
        let s = s.trim().to_lowercase();
        let (s, pm) = if !self.pm.is_empty() && s.ends_with(&self.pm) { (s[..s.len() - self.pm.len()].trim(), Some(true)) }
            else if !self.am.is_empty() && s.ends_with(&self.am) { (s[..s.len() - self.am.len()].trim(), Some(false)) }
            else { (s.as_str(), None) };
        let mut parts = s.split(self.time_sep);
        let h: u16 = parts.next()?.trim().parse().ok()?;
        let m: u16 = parts.next().map(|m| m.trim().parse().ok()).unwrap_or(Some(0))?;
        let h = match pm { Some(true) => h % 12 + 12, Some(false) => h % 12, None => h };
        (m < 60 && h <= 24 && h * 60 + m <= 1440).then(|| h * 60 + m)
    }
    fn date(&self, s: &str) -> Option<(NaiveDate, Option<u16>)> {
        let s = s.trim().to_lowercase();
        if s.is_empty() || s == "na" { return None; }
        let (mut parts, mut time): (Vec<String>, Option<String>) = (vec![], None);
        for tok in s.split_whitespace().map(|t| t.trim_matches(',')) {
            if !tok.is_empty() && (tok == self.am || tok == self.pm) { if let Some(t) = time.as_mut() { t.push_str(tok); } }
            else if time.is_none() && tok.contains(self.time_sep) && (self.time_sep != self.date_sep || !parts.is_empty()) { time = Some(tok.into()); }
            else if !(tok.chars().all(char::is_alphabetic) && tok.get(..3).is_some_and(|x| WEEKDAYS.contains(&x) && !MONTHS.contains(&x))) {
                parts.extend(tok.split(self.date_sep).map(|p| p.trim_matches('\'').to_string()).filter(|p| !p.is_empty()));
            }
        }
        let mon = parts.iter().find_map(|p| MONTHS.iter().position(|m| p.len() >= 3 && p.starts_with(m)).map(|i| i as u32 + 1));
        let nums: Vec<&String> = parts.iter().filter(|p| p.chars().all(|c| c.is_ascii_digit())).collect();
        let n = |i: usize| nums.get(i)?.parse::<u32>().ok();
        let yr = |i: usize| -> Option<i32> {
            let p = nums.get(i)?; let y: i32 = p.parse().ok()?;
            Some(if p.len() <= 2 { let y = self.base_year - self.base_year.rem_euclid(100) + y; if y < self.base_year { y + 100 } else { y } } else { y })
        };
        let (y, m, d) = match (mon, nums.len()) {
            (Some(m), 2) if self.order == 2 => (yr(0)?, m, n(1)?), (Some(m), 2) => (yr(1)?, m, n(0)?), (Some(m), 1) => (self.year, m, n(0)?),
            (None, 3..) => match self.order { 0 => (yr(2)?, n(0)?, n(1)?), 2 => (yr(0)?, n(1)?, n(2)?), _ => (yr(2)?, n(1)?, n(0)?) },
            (None, 2) => if self.order == 1 { (self.year, n(1)?, n(0)?) } else { (self.year, n(0)?, n(1)?) },
            _ => return None,
        };
        Some((NaiveDate::from_ymd_opt(y, m, d).filter(|&d| date_in_range(d))?, time.and_then(|t| self.time(&t))))
    }
}

#[derive(Default)] struct RawCal { name: String, days: [i64; 7], hours: [Option<Vec<String>>; 7], exceptions: Vec<Vec<String>> }
#[derive(Default)] struct RawRes { fields: Vec<String>, cal: Option<RawCal> }
#[derive(Default)] struct RawTask { fields: Vec<String>, notes: String, assignments: Vec<Vec<String>> }

fn read_periods(fmt: &Fmt, f: &[String]) -> Periods {
    let mut out = vec![];
    for pair in f.chunks(2) {
        let (Some(a), Some(b)) = (pair.first().and_then(|x| fmt.time(x)), pair.get(1).and_then(|x| fmt.time(x))) else { continue };
        let b = if b == 0 { 1440 } else { b };
        if b > a { out.push((a, b)); }
    }
    normalize(&mut out);
    out
}

fn build_calendar(fmt: &Fmt, raw: &RawCal, uid: u32, name: &str, base: Option<u32>) -> WorkCalendar {
    let periods_or_std = |f: &[String]| { let p = read_periods(fmt, f); if p.is_empty() { standard_day() } else { p } };
    let week = std::array::from_fn(|d| match raw.days[d] { 0 => Some(vec![]), 1 => Some(raw.hours[d].as_deref().map(periods_or_std).unwrap_or_else(standard_day)), _ => None });
    let mut cal = WorkCalendar { uid, name: name.into(), base, week, exceptions: vec![] };
    cal.fill_base_defaults();
    for e in &raw.exceptions {
        let Some((from, _)) = e.first().and_then(|x| fmt.date(x)) else { continue };
        let to = e.get(1).and_then(|x| fmt.date(x)).map_or(from, |x| x.0).max(from);
        let periods = if e.get(2).is_some_and(|w| flag_is_set(w)) { periods_or_std(e.get(3..).unwrap_or(&[])) } else { vec![] };
        cal.exceptions.push(CalException { name: "Exception".into(), from, to, periods });
    }
    cal.exceptions.sort_by_key(|e| e.from);
    cal
}

struct Pos(HashMap<u32, usize>);
impl Pos {
    fn get<'a>(&self, fs: &'a [String], id: u32) -> &'a str { self.0.get(&id).and_then(|&i| fs.get(i)).map_or("", |s| s.trim()) }
    fn t<'a>(&self, t: &'a RawTask, id: u32) -> &'a str { self.get(&t.fields, id) }
    fn r<'a>(&self, r: &'a RawRes, id: u32) -> &'a str { self.get(&r.fields, id) }
}

fn field_positions<S: AsRef<str>>(num: &Option<Vec<String>>, txt: &Option<Vec<String>>, names: &[(u32, S)]) -> Pos {
    let mut out = HashMap::new();
    if let Some(list) = num {
        for (i, f) in list.iter().enumerate() { if let Ok(n) = f.trim().parse() { out.entry(n).or_insert(i); } }
    } else if let Some(list) = txt {
        for (i, f) in list.iter().enumerate() {
            if let Some((n, _)) = names.iter().find(|(_, name)| name.as_ref().eq_ignore_ascii_case(f.trim())) { out.entry(*n).or_insert(i); }
        }
    }
    Pos(out)
}

/// Read an MPX file from its bytes (see `decode` for the character sets understood).
pub fn read_mpx_bytes(data: &[u8], fallback_name: &str) -> Result<Project, String> { read_mpx(&decode(data), fallback_name) }

/// Read an MPX file into a scheduled `Project`.
pub fn read_mpx(text: &str, fallback_name: &str) -> Result<Project, String> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with("MPX") { return Err("This is not an MPX file (it does not start with \"MPX\").".into()); }
    let delim = text[3..].chars().next().filter(|&c| c != '\r' && c != '\n').unwrap_or(',');
    let today = chrono::Local::now().date_naive();
    let mut fmt = Fmt { order: 1, date_sep: '/', time_sep: ':', dec: '.', am: "am".into(), pm: "pm".into(), base_year: today.year() - 80, year: today.year(), mpd: DAY_MIN, mpw: WEEK_MIN };
    let (mut currency, mut defaults, mut header) = (String::new(), vec![], vec![]);
    let (mut base_cals, mut resources, mut tasks): (Vec<RawCal>, Vec<RawRes>, Vec<RawTask>) = (vec![], vec![], vec![]);
    let (mut res_num, mut res_text, mut task_num, mut task_text) = (None, None, None, None);
    for line in text.split(['\r', '\n']).skip(1).filter(|l| !l.trim().is_empty()) {
        let mut f = split_record(line, delim);
        let Ok(rec) = f.remove(0).trim().parse::<u32>() else { continue };
        let get = |i: usize| f.get(i).map_or("", |s| s.trim());
        match rec {
            10 => { currency = get(0).into(); if let Some(c) = get(4).chars().next() { fmt.dec = c; } }
            11 => defaults = f,
            12 => {
                if let Ok(o) = get(0).parse::<u8>() { fmt.order = o.min(2); }
                if let Some(c) = f.get(3).and_then(|s| s.chars().next()) { fmt.date_sep = c; }
                if let Some(c) = f.get(4).and_then(|s| s.chars().next()) { fmt.time_sep = c; }
                fmt.am = get(5).to_lowercase(); fmt.pm = get(6).to_lowercase();
            }
            20 | 55 => {
                let c = RawCal { name: get(0).into(), days: std::array::from_fn(|d| get(d + 1).parse().unwrap_or(if rec == 20 { 1 } else { 2 })), ..Default::default() };
                if rec == 20 { base_cals.push(c); } else if let Some(r) = resources.last_mut() { r.cal = Some(c); }
            }
            25 | 26 | 56 | 57 => if let Some(c) = if rec < 50 { base_cals.last_mut() } else { resources.last_mut().and_then(|r| r.cal.as_mut()) } {
                if rec == 25 || rec == 56 { if let Ok(day @ 1..=7) = get(0).parse::<usize>() { c.hours[day - 1] = Some(f[1..].to_vec()); } } else { c.exceptions.push(f); }
            },
            30 => header = f, 40 => res_text = Some(f), 41 => res_num = Some(f), 50 => resources.push(RawRes { fields: f, cal: None }),
            60 => task_text = Some(f), 61 => task_num = Some(f), 70 => tasks.push(RawTask { fields: f, ..Default::default() }),
            71 | 75 => if let Some(t) = tasks.last_mut() { if rec == 71 { t.notes = f.join(&delim.to_string()); } else { t.assignments.push(f); } },
            _ => {}
        }
    }
    if !tasks.is_empty() && task_num.is_none() && task_text.is_none() { return Err("This MPX file has no task field list (record 60 or 61).".into()); }
    let (tf, rf) = (field_positions(&task_num, &task_text, &task_fields()), field_positions(&res_num, &res_text, RES_FIELDS));
    let hget = |i: usize| header.get(i).map_or("", |s| s.trim());
    let dnum = |i: usize| defaults.get(i).and_then(|s| fmt.num(s));
    let mpd = dnum(3).map(|h| (h * 60.0).round() as i64).filter(|m| (60..=1440).contains(m)).unwrap_or(DAY_MIN);
    let mpw = dnum(4).map(|h| (h * 60.0).round() as i64).filter(|m| (60..=10080).contains(m)).unwrap_or(mpd * 5);
    fmt.mpd = mpd; fmt.mpw = mpw;
    if let Some((d, _)) = fmt.date(hget(4)) { fmt.year = d.year(); }

    let mut calendars: Vec<_> = base_cals.iter().enumerate().map(|(i, c)| {
        let tmp;
        build_calendar(&fmt, c, i as u32 + 1, if c.name.is_empty() { tmp = format!("Calendar {}", i + 1); &tmp } else { &c.name }, None)
    }).collect();
    if calendars.is_empty() { calendars.push(WorkCalendar::standard(1)); }
    let base_names: Vec<(String, u32)> = calendars.iter().map(|c| (c.name.clone(), c.uid)).collect();
    let by_name = |name: &str| base_names.iter().find(|c| c.0 == name).or_else(|| base_names.iter().find(|c| c.0.eq_ignore_ascii_case(name))).map(|c| c.1);
    let calendar_uid = by_name(hget(3)).unwrap_or(calendars[0].uid);
    let pcal = Cal::resolve(&calendars, calendar_uid);
    let at_cal = |s: &str, end: bool| fmt.date(s).map(|(d, t)| t.map(|m| at(d, m)).unwrap_or_else(|| if end { pcal.day_end(d) } else { pcal.day_start(d) }));

    let is_task0 = |t: &RawTask| { let lvl = tf.t(t, 3); lvl == "0" || (lvl.is_empty() && fmt.int(tf.t(t, 98)) == Some(0)) };
    let first_task = tasks.iter().filter(|t| !is_task0(t)).filter_map(|t| fmt.date(tf.t(t, 50))).map(|d| d.0).min();
    let start = match (fmt.date(hget(4)).map(|d| d.0), first_task) { (Some(a), Some(b)) => a.min(b), (a, b) => a.or(b).unwrap_or(today) };
    let mut proj = Project::new_blank(start);
    proj.start = start; proj.calendars = calendars; proj.calendar_uid = calendar_uid;
    proj.minutes_per_day = mpd; proj.minutes_per_week = mpw; proj.source = "MPX".into(); proj.manager = hget(2).into();
    if !currency.is_empty() { proj.currency = currency; }
    let task0_name = tasks.iter().find(|t| is_task0(t)).map_or("", |t| tf.t(t, 1));
    proj.name = [hget(0), task0_name, fallback_name].into_iter().find(|n| !n.is_empty()).unwrap_or("").into();

    let mut custom = vec![];
    for f in (4..=13).chain(140..=144) {
        if tasks.iter().filter(|t| !is_task0(t)).any(|t| { let v = tf.t(t, f); !v.is_empty() && (f < 140 || fmt.num(v).is_some_and(|n| n != 0.0)) }) {
            let field = custom_field_name(f).unwrap();
            custom.push(f);
            proj.custom_fields.push(CustomField { name: field.clone(), field_id: task_field_id(&field).map_or(0, |i| 0x0B40_0000 + i as u32), field, numeric: f >= 140 });
        }
    }

    let (mut file_starts, mut id_uid, mut used) = (HashMap::new(), HashMap::new(), HashSet::new());
    let (mut rel_text, mut actual_days, mut baselines, mut raw_of) = (vec![], vec![], vec![], vec![]);
    let valid_uid = |u: &i64| (1..=i32::MAX as i64).contains(u);
    let mut fresh = tasks.iter().filter_map(|t| fmt.int(tf.t(t, 98))).filter(|u| valid_uid(u)).max().unwrap_or(0) as u32 + 1;
    let mut next_id = if tasks.first().is_some_and(|t| is_task0(t)) { 0 } else { 1 };
    for (k, t) in tasks.iter().enumerate() {
        let id = fmt.int(tf.t(t, 90)).unwrap_or(next_id); next_id = id + 1;
        let name = tf.t(t, 1);
        if is_task0(t) || (name.is_empty() && tf.t(t, 40).is_empty() && tf.t(t, 50).is_empty()) { continue; }
        let uid = fmt.int(tf.t(t, 98)).filter(|u| valid_uid(u) && !used.contains(&(*u as u32))).map(|u| u as u32).unwrap_or_else(|| { fresh += 1; fresh - 1 });
        used.insert(uid);
        let (st, fin) = (at_cal(tf.t(t, 50), false), at_cal(tf.t(t, 51), true));
        let dur = match (fmt.minutes(tf.t(t, 40)), st, fin) { (Some(d), _, _) => d.max(0), (None, Some(a), Some(b)) => pcal.work_between(a, b).max(0), _ => 0 };
        let mut task = Task::new(uid, name, dur);
        task.level = fmt.int(tf.t(t, 3)).unwrap_or(1).max(1) as u32;
        task.percent = fmt.num(tf.t(t, 44)).unwrap_or(0.0).round().clamp(0.0, 100.0) as u8;
        task.milestone = flag_is_set(tf.t(t, 81)); task.notes = t.notes.clone();
        task.task_type = if flag_is_set(tf.t(t, 80)) { TaskType::FixedDuration } else { TaskType::FixedUnits };
        let (pr, ct) = (tf.t(t, 95), tf.t(t, 91));
        task.priority = PRIORITIES.iter().position(|n| n.eq_ignore_ascii_case(pr)).map(|i| (i as u32 + 1) * 100)
            .unwrap_or_else(|| fmt.int(pr).filter(|v| (0..=1000).contains(v)).unwrap_or(500) as u32);
        task.constraint_type = ConstraintType::ALL.iter().find(|c| c.label().eq_ignore_ascii_case(ct)).copied().unwrap_or_else(|| ConstraintType::from_ms(fmt.int(ct).unwrap_or(0)));
        if task.constraint_type.needs_date() { task.constraint = at_cal(tf.t(t, 68), task.constraint_type.on_finish()); }
        let (a_s, a_f) = (fmt.date(tf.t(t, 58)), fmt.date(tf.t(t, 59)));
        task.actual_start = a_s.and_then(|(d, m)| m.map(|m| at(d, m))); task.actual_finish = a_f.and_then(|(d, m)| m.map(|m| at(d, m)));
        let day_only = (a_s.filter(|x| x.1.is_none()).map(|x| x.0), a_f.filter(|x| x.1.is_none() && a_s.is_some()).map(|x| x.0));
        if day_only.0.is_some() || day_only.1.is_some() { actual_days.push((proj.tasks.len(), day_only.0, day_only.1)); }
        if let (Some(bs), Some(bf)) = (fmt.date(tf.t(t, 56)), fmt.date(tf.t(t, 57))) { baselines.push((proj.tasks.len(), bs, bf, fmt.minutes(tf.t(t, 41)))); }
        if let Some(st) = st { file_starts.insert(uid, st); }
        let r74 = tf.t(t, 74);
        let (by_uid, rels) = (!r74.is_empty(), if !r74.is_empty() { r74 } else { tf.t(t, 70) });
        if !rels.is_empty() { rel_text.push((proj.tasks.len(), rels, by_uid)); }
        if !custom.is_empty() {
            task.custom = custom.iter().map(|&f| { let v = tf.t(t, f); match (f >= 140, fmt.num(v)) { (true, Some(n)) if n != 0.0 => fmt_custom_number(n), (true, _) => String::new(), _ => v.into() } }).collect();
        }
        id_uid.insert(id, uid); raw_of.push(k); proj.tasks.push(task);
    }

    let uid_set: HashSet<u32> = proj.tasks.iter().map(|t| t.uid).collect();
    let mut pct_lags = vec![];
    for (ti, txt, by_uid) in rel_text {
        for r in txt.split(delim).map(str::trim) {
            let digits = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
            let Ok(n) = r[..digits].parse::<i64>() else { continue };
            let Some(pred) = (if by_uid { u32::try_from(n).ok().filter(|u| uid_set.contains(u)) } else { id_uid.get(&n).copied() }) else { continue };
            if proj.tasks[ti].preds.iter().any(|l| l.pred == pred) { continue; }
            let rest = &r[digits..];
            let (kind, rest) = rest.get(..2).and_then(|k| LinkType::ALL.into_iter().find(|t| t.label().eq_ignore_ascii_case(k))).map_or((LinkType::FS, rest), |k| (k, &rest[2..]));
            let lag = match fmt.dur(rest.trim().trim_start_matches('+')) { Some(Dur::Min(m)) if !rest.trim().is_empty() => m, Some(Dur::Pct(p)) => { pct_lags.push((ti, proj.tasks[ti].preds.len(), p)); 0 } _ => 0 };
            proj.tasks[ti].preds.push(Link { pred, kind, lag });
        }
    }
    proj.resolve_pct_lags(&pct_lags);
    for &(ti, li, _) in &pct_lags { proj.tasks[ti].preds[li].lag = proj.tasks[ti].preds[li].lag.clamp(-MAX_SPAN, MAX_SPAN); }

    let (mut res_id, mut next_res) = (HashMap::new(), 1i64);
    for r in &resources {
        let id = fmt.int(rf.r(r, 40)).unwrap_or(next_res); next_res = id + 1;
        let (uid, name) = (fmt.int(rf.r(r, 49)).unwrap_or(id), rf.r(r, 1));
        if !valid_uid(&uid) || name.is_empty() || proj.resources.iter().any(|x| x.uid == uid as u32) { continue; }
        let mut res = Resource::new(uid as u32, name);
        let ini = rf.r(r, 2);
        if !ini.is_empty() { res.initials = ini.into(); }
        res.group = rf.r(r, 3).into(); res.max_units = fmt.units(rf.r(r, 41)).unwrap_or(1.0);
        res.rate = fmt.rate(rf.r(r, 42)).unwrap_or(0.0); res.cost_per_use = fmt.num(rf.r(r, 44)).unwrap_or(0.0);
        if let Some(c) = &r.cal { let cuid = proj.alloc_cal_uid(); proj.calendars.push(build_calendar(&fmt, c, cuid, name, Some(by_name(&c.name).unwrap_or(calendar_uid)))); res.calendar = Some(cuid); }
        res_id.insert(id, res.uid); proj.resources.push(res);
    }
    let res_uids: HashSet<u32> = proj.resources.iter().map(|r| r.uid).collect();
    for (row, &k) in raw_of.iter().enumerate() {
        for a in &tasks[k].assignments {
            let get = |i: usize| a.get(i).map_or("", |s| s.trim());
            let Some(ru) = fmt.int(get(12)).and_then(|u| u32::try_from(u).ok()).filter(|u| res_uids.contains(u)).or_else(|| fmt.int(get(0)).and_then(|id| res_id.get(&id).copied())) else { continue };
            let t = &mut proj.tasks[row];
            if t.has_resource(ru) { continue; }
            let units = fmt.units(get(1)).unwrap_or(1.0).max(0.0);
            t.assignments.push(Assignment::new(ru, units, fmt.minutes(get(2)).unwrap_or_else(|| span(t.duration as f64 * units))));
        }
    }

    if !actual_days.is_empty() || !baselines.is_empty() {
        proj.normalize_levels(); proj.drop_direct_cycles();
        if !actual_days.is_empty() {
            proj.schedule();
            for &(i, s, _) in &actual_days { if let Some(d) = s { let w = { let t = &proj.tasks[i]; if t.start.date() == d { t.start } else { proj.task_calendar(t).day_start(d) } }; proj.tasks[i].actual_start = Some(w); } }
            proj.schedule();
            for &(i, _, f) in &actual_days { if let Some(d) = f { let w = { let t = &proj.tasks[i]; if t.finish.date() == d { t.finish } else { proj.task_calendar(t).day_end(d) } }; proj.tasks[i].actual_finish = Some(w); } }
        }
        if !baselines.is_empty() {
            proj.schedule();
            for (i, (bs, bt), (bf, ft), bdur) in baselines {
                let (start, finish) = {
                    let (t, cal) = (&proj.tasks[i], proj.task_calendar(&proj.tasks[i]));
                    let zero = bdur == Some(0) || (bdur.is_none() && bs == bf && t.duration == 0);
                    let start = bt.map(|m| at(bs, m)).unwrap_or_else(|| if zero && t.start.date() == bs { t.start } else if zero && !t.preds.is_empty() { cal.day_end(bs) } else { cal.day_start(bs) });
                    (start, ft.map(|m| at(bf, m)).unwrap_or_else(|| if zero { start } else { cal.day_end(bf) }))
                };
                proj.tasks[i].baseline = Some((start, finish.max(start)));
            }
        }
    }
    proj.finalize_import(&file_starts);
    Ok(proj)
}

fn quote(v: &str) -> String {
    let v = v.replace("\r\n", "\u{7f}").replace(['\r', '\n'], "\u{7f}");
    if v.contains('"') { format!("\"{}\"", v.replace('"', "\"\"")) } else if v.contains(',') { format!("\"{v}\"") } else { v }
}
fn record(s: &mut String, n: u32, fields: &[&str]) {
    let mut end = fields.len();
    while end > 0 && fields[end - 1].is_empty() { end -= 1; }
    s.push_str(&n.to_string());
    for &f in &fields[..end] { s.push(','); s.push_str(&quote(f)); }
    s.push_str("\r\n");
}
fn record_s(s: &mut String, n: u32, fields: &[String]) { record(s, n, &fields.iter().map(String::as_str).collect::<Vec<_>>()); }
fn dur_text(min: i64, mpd: i64) -> String {
    let a = min.abs();
    if a == 0 { "0d".into() }
    else if (a * 100) % mpd.max(1) == 0 { format!("{}d", fmt_num(min as f64 / mpd as f64)) }
    else if (a * 100) % 60 == 0 { format!("{}h", fmt_num(min as f64 / 60.0)) } else { format!("{min}m") }
}
fn work_text(min: i64) -> String { if (min * 100) % 60 == 0 { format!("{}h", fmt_num(min as f64 / 60.0)) } else { format!("{min}m") } }
fn date_text(d: NaiveDateTime) -> String { d.format("%d/%m/%Y").to_string() }
fn yes_no(b: bool) -> String { if b { "Yes" } else { "No" }.into() }
fn time_text(m: u16) -> String {
    let h = (m / 60) % 24;
    let (h12, ap) = match h { 0 => (12, "am"), 1..=11 => (h, "am"), 12 => (12, "pm"), _ => (h - 12, "pm") };
    format!("{:02}:{:02} {}", h12, m % 60, ap)
}

fn write_calendar(s: &mut String, base: bool, name: &str, week: &[Option<Periods>; 7], exceptions: &[CalException]) {
    let (rc, rh, re) = if base { (20, 25, 26) } else { (55, 56, 57) };
    record(s, rc, &std::iter::once(name).chain(week.iter().map(|w| match w { Some(p) if p.is_empty() => "0", Some(_) => "1", None => "2" })).collect::<Vec<_>>());
    let times = |p: &Periods| p.iter().take(3).flat_map(|&(a, b)| [time_text(a), time_text(b)]).collect::<Vec<_>>();
    for (d, w) in week.iter().enumerate() {
        if let Some(p) = w { record_s(s, rh, &std::iter::once((d + 1).to_string()).chain(times(p)).collect::<Vec<_>>()); }
    }
    let mut ex: Vec<&CalException> = exceptions.iter().collect();
    ex.sort_by_key(|e| e.from);
    for e in ex {
        record_s(s, re, &[e.from.format("%d/%m/%Y").to_string(), e.to.format("%d/%m/%Y").to_string(), if e.working() { "1" } else { "0" }.into()].into_iter().chain(times(&e.periods)).collect::<Vec<_>>());
    }
}

fn flatten(cals: &[WorkCalendar], uid: u32, stop: &dyn Fn(u32) -> bool) -> ([Option<Periods>; 7], Vec<CalException>, Option<u32>) {
    let (mut chain, mut anchor, mut cur): (Vec<&WorkCalendar>, Option<u32>, _) = (vec![], None, cals.iter().find(|c| c.uid == uid));
    while let Some(c) = cur {
        if chain.iter().any(|x| x.uid == c.uid) { break; }
        chain.push(c);
        match c.base { Some(b) if stop(b) => { anchor = Some(b); break; } Some(b) => cur = cals.iter().find(|x| x.uid == b), None => break }
    }
    let week = std::array::from_fn(|d| chain.iter().find_map(|c| c.week[d].clone()));
    let exceptions = if chain.len() <= 1 { chain.first().map(|c| c.exceptions.clone()).unwrap_or_default() } else {
        let mut days = BTreeMap::new();
        for e in chain.iter().rev().flat_map(|c| &c.exceptions) {
            let mut d = e.from;
            while d <= e.to.min(e.from + Duration::days(366 * 20)) { days.insert(d, e.periods.clone()); d += Duration::days(1); }
        }
        let mut out: Vec<CalException> = vec![];
        for (d, p) in days {
            match out.last_mut() { Some(e) if e.periods == p && e.to.succ_opt() == Some(d) => e.to = d, _ => out.push(CalException { name: "Exception".into(), from: d, to: d, periods: p }) }
        }
        out
    };
    (week, exceptions, anchor)
}

/// The bytes of an MPX file in ANSI (Windows-1252) or the first MPX code page that fits.
pub fn write_mpx_bytes(p: &Project) -> Result<Vec<u8>, String> {
    let text = write_mpx(p);
    let body = text.split_once('\n').map_or("", |(_, b)| b);
    let mut missing: Vec<char> = vec![];
    for cp in ["ANSI", "RU", "850", "437", "MAC"] {
        match encode(body, cp) {
            Ok(mut b) => { let mut out = format!("MPX,Microsoft Project for Windows,4.0,{cp}\r\n").into_bytes(); out.append(&mut b); return Ok(out); }
            Err(m) if missing.is_empty() || m.len() < missing.len() => missing = m,
            Err(_) => {}
        }
    }
    let shown: String = missing.iter().take(10).map(|c| format!(" {c}")).collect();
    Err(format!("This plan can't be saved as MPX: an MPX file can't hold some of its characters ({}{}). Save it as a PlanDeck file or Project XML (.xml) instead, or change those characters.", shown.trim_start(), if missing.len() > 10 { " ..." } else { "" }))
}

/// The project as an MPX 4.0 file, in the formats MPXJ's MPXWriter uses.
pub fn write_mpx(p: &Project) -> String {
    let mut s = String::from("MPX,Microsoft Project for Windows,4.0,ANSI\r\n");
    let (cur, pcal, md) = (if p.currency.is_empty() { "$" } else { p.currency.as_str() }, p.calendar(), p.minutes_per_day);
    let money = |v: f64| { let c = (v * 100.0).round() as i64; format!("{}{cur}{}.{:02}", if c < 0 { "-" } else { "" }, c.unsigned_abs() / 100, c.unsigned_abs() % 100) };
    let (hpd, hpw, zero_rate) = (format!("{:.2}", md as f64 / 60.0), format!("{:.2}", p.minutes_per_week as f64 / 60.0), format!("{}/h", money(0.0)));
    let ds = { let t = pcal.day_start(p.start); (t.hour() * 60 + t.minute()).to_string() };
    record(&mut s, 10, &[cur, "1", "2", ",", "."]);
    record(&mut s, 11, &["2", "0", "1", &hpd, &hpw, &zero_rate, &zero_rate, "1", "1"]);
    record(&mut s, 12, &["1", "0", &ds, "/", ":", "am", "pm", "20", "20"]);

    let res_cals: HashSet<u32> = p.resources.iter().filter_map(|r| r.calendar).filter(|u| *u != p.calendar_uid && p.calendar_by_uid(*u).is_some_and(|c| !c.is_base())).collect();
    let (mut names, mut taken, std) = (HashMap::new(), HashSet::new(), WorkCalendar::standard(0));
    for c in p.calendars.iter().filter(|c| !res_cals.contains(&c.uid)) {
        let stem = if c.name.trim().is_empty() { format!("Calendar {}", c.uid) } else { c.name.trim().to_string() };
        let (mut name, mut k) = (stem.clone(), 2);
        while !taken.insert(name.to_lowercase()) { name = format!("{stem} ({k})"); k += 1; }
        let (mut week, ex, _) = flatten(&p.calendars, c.uid, &|_| false);
        for d in 0..7 { if week[d].is_none() { week[d] = std.week[d].clone(); } }
        write_calendar(&mut s, true, &name, &week, &ex);
        names.insert(c.uid, name);
    }
    let (pname, start, finish) = (names.get(&p.calendar_uid).cloned().unwrap_or_else(|| "Standard".into()), p.start_moment(), p.finish_date());
    record(&mut s, 30, &[&p.name, "", &p.manager, &pname, &date_text(start), &date_text(finish), "0"]);
    record(&mut s, 40, &RES_FIELDS.iter().map(|f| f.1).collect::<Vec<_>>());
    record_s(&mut s, 41, &RES_FIELDS.iter().map(|f| f.0.to_string()).collect::<Vec<_>>());
    let res_ids: HashMap<u32, usize> = p.resources.iter().enumerate().map(|(i, r)| (r.uid, i + 1)).collect();
    for (i, r) in p.resources.iter().enumerate() {
        record(&mut s, 50, &[&r.name, &r.initials, &r.group, &(i + 1).to_string(), &fmt_num(r.max_units), &format!("{}/h", money(r.rate)), &money(r.cost_per_use), &r.uid.to_string()]);
        if let Some(cu) = r.calendar.filter(|u| p.calendar_by_uid(*u).is_some()) {
            let (base, week, ex) = if res_cals.contains(&cu) { let (w, e, a) = flatten(&p.calendars, cu, &|u| names.contains_key(&u)); (a.and_then(|a| names.get(&a)).unwrap_or(&pname), w, e) } else { (&names[&cu], Default::default(), vec![]) };
            write_calendar(&mut s, false, base, &week, &ex);
        }
    }

    let (wbs, rollup) = (p.wbs_numbers(), p.rollup_cost_work());
    let row_of: HashMap<u32, usize> = p.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
    let mut custom: Vec<(u32, usize)> = vec![];
    for (k, f) in p.custom_fields.iter().enumerate() {
        if let Some(n) = (4..=13).chain(140..=144).find(|&n| custom_field_name(n).unwrap().eq_ignore_ascii_case(f.kind_name().trim())).filter(|n| !custom.iter().any(|c| c.0 == *n)) { custom.push((n, k)); }
    }
    let (total_work, total_cost) = p.tasks.iter().zip(&rollup).filter(|(t, _)| t.level <= 1).fold((0.0, 0.0), |(w, c), (_, r)| (w + r.1, c + r.0));
    let mut rows: Vec<BTreeMap<u32, String>> = vec![BTreeMap::from([
        (1, p.name.clone()), (2, "0".into()), (3, "0".into()), (20, work_text((total_work * 60.0).round() as i64)),
        (30, money(total_cost)), (40, dur_text(pcal.work_between(start, finish).max(0), md)), (50, date_text(start)),
        (51, date_text(finish)), (80, yes_no(false)), (81, yes_no(false)), (90, "0".into()),
        (91, ConstraintType::Asap.label().into()), (95, "Medium".into()), (98, "0".into()), (99, "0".into()), (120, yes_no(true)),
    ])];
    for (i, t) in p.tasks.iter().enumerate() {
        let (tcal, kind) = (p.task_calendar(t), t.constraint_kind());
        let preds: String = t.preds.iter().filter_map(|l| {
            let mut x = (row_of.get(&l.pred)? + 1).to_string();
            if l.kind != LinkType::FS || l.lag != 0 { x.push_str(l.kind.label()); }
            if l.lag != 0 { if l.lag > 0 { x.push('+'); } x.push_str(&dur_text(l.lag, md)); }
            Some(x)
        }).collect::<Vec<_>>().join(",");
        let mut r: BTreeMap<u32, String> = BTreeMap::from([
            (1, t.name.clone()), (2, wbs[i].clone()), (3, t.level.to_string()), (20, work_text((rollup[i].1 * 60.0).round() as i64)),
            (30, money(rollup[i].0)), (40, dur_text(t.duration, md)), (44, format!("{}%", t.percent.min(100))),
            (50, date_text(t.start)), (51, date_text(t.finish)), (70, preds), (80, yes_no(t.task_type == TaskType::FixedDuration)),
            (81, yes_no(t.is_milestone())), (82, yes_no(t.critical)), (90, (i + 1).to_string()), (91, kind.label().into()),
            (95, PRIORITIES[(t.priority.clamp(100, 1000) / 100 - 1) as usize].into()), (98, t.uid.to_string()), (99, wbs[i].clone()), (120, yes_no(t.summary)),
        ]);
        if !t.summary {
            let a = t.actual_duration();
            r.extend([(42, dur_text(a, md)), (43, dur_text(t.duration - a, md))]);
            if let Some(s) = t.actual_start.or((t.percent > 0).then_some(t.start)) {
                r.insert(58, date_text(s));
                if let Some(f) = t.actual_finish.or((t.percent >= 100).then_some(t.finish)) { r.insert(59, date_text(f)); }
            }
        }
        if let Some((bs, bf)) = t.baseline { r.extend([(41, dur_text(tcal.work_between(bs, bf).max(0), md)), (56, date_text(bs)), (57, date_text(bf))]); }
        if let (true, Some(c)) = (kind.needs_date(), t.constraint) { r.insert(68, date_text(c)); }
        for &(n, k) in &custom { let v = p.custom_value(i, k).trim(); r.insert(n, if n >= 140 { v.parse::<f64>().map(|x| format!("{x:.2}")).unwrap_or_default() } else { v.into() }); }
        rows.push(r);
    }
    let tfields = task_fields();
    let fields: Vec<&(u32, String)> = tfields.iter().filter(|(f, _)| rows.iter().any(|r| r.get(f).is_some_and(|v| !v.is_empty()))).collect();
    record(&mut s, 60, &fields.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>());
    record_s(&mut s, 61, &fields.iter().map(|(f, _)| f.to_string()).collect::<Vec<_>>());
    for (k, r) in rows.iter().enumerate() {
        record(&mut s, 70, &fields.iter().map(|(f, _)| r.get(f).map_or("", String::as_str)).collect::<Vec<_>>());
        let Some(t) = k.checked_sub(1).map(|i| &p.tasks[i]) else { continue };
        if !t.notes.is_empty() { record(&mut s, 71, &[&t.notes]); }
        let pct = t.percent.min(100) as i64;
        for a in &t.assignments {
            let Some(res) = p.res_by_uid(a.res) else { continue };
            let work = if res.kind == ResKind::Work { a.work } else { 0 };
            record(&mut s, 75, &[&res_ids[&a.res].to_string(), &fmt_num(a.units), &work_text(work), "", &work_text(work * pct / 100), "", &money(res.assignment_cost(a.units, a.work)), "", "", &date_text(t.start), &date_text(t.finish), "", &a.res.to_string()]);
            s.push_str("76,,0,0,NA,NA\r\n");
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(y: i32, m: u32, day: u32) -> NaiveDate { NaiveDate::from_ymd_opt(y, m, day).unwrap() }
    fn ex(from: NaiveDate, to: NaiveDate, periods: Periods) -> CalException { CalException { name: "Exception".into(), from, to, periods } }
    fn edit_tasks(pick: impl Fn(usize) -> bool, field: &str, set: impl Fn(&str) -> String) -> (Project, String) {
        let mut p = Project::sample(d(2026, 12, 4)); p.schedule();
        let text = write_mpx(&p);
        let lines: Vec<&str> = text.lines().collect();
        let col = lines.iter().find(|l| l.starts_with("61,")).unwrap().split(',').position(|f| f.trim() == field).unwrap();
        let mut row = 0;
        let edited: Vec<String> = lines.iter().map(|l| {
            if !l.starts_with("70,") || l.contains('"') { return (*l).to_string(); }
            row += 1;
            let mut f: Vec<String> = l.split(',').map(String::from).collect();
            if row > 1 && pick(row - 2) { while f.len() <= col { f.push(String::new()); } f[col] = set(&f[col]); }
            f.join(",")
        }).collect();
        (p, edited.join("\r\n"))
    }

    #[test] fn sample_round_trip() {
        let mut p = Project::sample(d(2026, 12, 4));
        p.calendars[0].exceptions.extend([ex(d(2026, 12, 19), d(2026, 12, 19), vec![(540, 780)]), ex(d(2026, 12, 24), d(2026, 12, 25), vec![])]);
        let c = p.ensure_resource_calendar(2).unwrap();
        let cal = p.calendars.iter_mut().find(|x| x.uid == c).unwrap();
        cal.week[5] = Some(vec![(480, 720)]); cal.week[6] = Some(vec![(480, 600), (660, 720), (780, 1440)]);
        cal.exceptions.push(ex(d(2026, 11, 30), d(2026, 12, 1), vec![]));
        p.ensure_resource_calendar(4).unwrap();
        p.resources[2].initials = "J,L".into(); p.resources[3].max_units = 0.5; p.resources[3].cost_per_use = 12.5;
        p.tasks[5].notes = "Line one, with \"quotes\"\nline two".into();
        let t8 = &mut p.tasks[8];
        t8.constraint_type = ConstraintType::Snet; t8.constraint = Some(t8.start + Duration::days(1)); t8.priority = 700; t8.task_type = TaskType::FixedDuration;
        p.tasks[18].preds[0] = Link { pred: p.tasks[14].uid, kind: LinkType::FF, lag: -DAY_MIN / 2 };
        let a16 = &mut p.tasks[16].assignments[0]; a16.units = 0.5; a16.work = 3 * 240;
        p.custom_fields.extend([
            CustomField { name: "Owner".into(), field: "Text2".into(), field_id: 0x0B40_0000 + 54, numeric: false },
            CustomField { name: "Score".into(), field: "Number1".into(), field_id: 0x0B40_0000 + 87, numeric: true },
            CustomField { name: "Site".into(), field: "Text1".into(), field_id: 0x0B40_0000 + 51, numeric: false },
        ]);
        p.set_custom_value(2, 0, "Ops, Facilities".into()); p.set_custom_value(3, 1, "4.5".into()); p.set_custom_value(4, 2, "Leeds".into());
        p.schedule();
        let text = write_mpx(&p);
        assert!(text.starts_with("MPX,Microsoft Project for Windows,4.0,ANSI\r\n10,$,1,2,\",\",.\r\n"));
        assert!(text.contains("\r\n26,24/12/2026,25/12/2026,0\r\n") && text.contains("\r\n70,Office Relocation,0,0,"));
        assert!(!text.contains("$-0.00"), "MPXJ cannot read a negative zero amount");
        let back = read_mpx(&text, "x").unwrap();
        assert_eq!((back.source.as_str(), back.name.as_str(), back.manager.as_str(), back.currency.as_str()), ("MPX", "Office Relocation", "Project Manager", "$"));
        assert_eq!((back.start, back.calendar_uid, back.minutes_per_day, back.minutes_per_week), (p.start, p.calendar_uid, p.minutes_per_day, p.minutes_per_week));
        assert_eq!((&back.calendars, back.tasks.len(), back.resources.len()), (&p.calendars, p.tasks.len(), p.resources.len()));
        for (a, b) in p.tasks.iter().zip(&back.tasks) {
            assert_eq!((a.uid, &a.name, a.level, a.duration, a.percent, a.start, a.finish), (b.uid, &b.name, b.level, b.duration, b.percent, b.start, b.finish), "{}", a.name);
            assert_eq!((a.actual_start, a.actual_finish, a.baseline, &a.preds), (b.actual_start, b.actual_finish, b.baseline, &b.preds), "{}", a.name);
            assert_eq!((a.constraint_kind(), a.constraint, a.priority, a.task_type), (b.constraint_kind(), b.constraint, b.priority, b.task_type), "{}", a.name);
            assert_eq!((&a.notes, &a.assignments, a.is_milestone(), a.summary), (&b.notes, &b.assignments, b.is_milestone(), b.summary), "{}", a.name);
        }
        for (a, b) in p.resources.iter().zip(&back.resources) {
            assert_eq!((a.uid, &a.name, &a.initials, &a.group, a.max_units, a.rate, a.cost_per_use, a.calendar), (b.uid, &b.name, &b.initials, &b.group, b.max_units, b.rate, b.cost_per_use, b.calendar), "{}", a.name);
        }
        let col = |f: &str| back.custom_fields.iter().position(|c| c.field == f).unwrap();
        assert_eq!(back.custom_fields.len(), 3);
        assert!(back.custom_fields.iter().all(|f| f.name == f.field), "{:?}", back.custom_fields);
        assert_eq!((back.custom_value(2, col("Text2")), back.custom_value(3, col("Number1")), back.custom_value(4, col("Text1"))), ("Ops, Facilities", "4.5", "Leeds"));
        assert!(back.tasks[19].deadline.is_none() && p.tasks[19].deadline.is_some());
        assert_eq!(read_mpx_bytes(&write_mpx_bytes(&back).unwrap(), "x").unwrap().tasks[5].notes, p.tasks[5].notes);
    }
    #[test] fn repeated_links_and_dotted_currencies() {
        let mut p = Project::sample(d(2026, 12, 4)); p.currency = "kr.".into(); p.resources[0].rate = 50.0; p.schedule();
        let text = write_mpx(&p);
        assert!(text.contains("kr.50"), "{text}");
        assert_eq!(read_mpx(&text, "x").unwrap().resources[0].rate, 50.0);
        let (_, edited) = edit_tasks(|i| i == 2, "70", |v| { assert!(!v.is_empty() && v.chars().all(|c| c.is_ascii_digit())); format!("\"{v},{v}SS+50%\"") });
        assert!(edited.contains("SS+50%") && read_mpx(&edited, "x").is_ok());
    }
    #[test] fn huge_lags_are_kept_in_range() {
        let pct = format!("FF+{}%", "9".repeat(30));
        for lag in ["FS+99999999999999999999999d", "SS-99999999999999999999999ed", &pct] {
            let (_, text) = edit_tasks(|i| i == 2, "70", |v| format!("{v}{lag}"));
            assert!(read_mpx(&text, "x").unwrap().tasks.iter().flat_map(|t| &t.preds).all(|l| l.lag.abs() <= MAX_SPAN), "{lag}");
        }
        let (_, text) = edit_tasks(|i| i == 2, "40", |_| format!("{}d", "9".repeat(400)));
        assert!(read_mpx(&text, "x").unwrap().tasks.iter().all(|t| t.duration.abs() <= MAX_SPAN));
    }
    #[test] fn a_link_type_is_read_in_ascii_only() {
        let (p, text) = edit_tasks(|i| i == 2, "70", |v| format!("{v}ß"));
        let back = read_mpx(&text, "x").unwrap();
        assert_eq!(back.tasks[2].preds.len(), p.tasks[2].preds.len());
        assert!(back.tasks[2].preds.iter().all(|l| l.kind == LinkType::FS));
    }
    #[test] fn times_out_of_range_are_rejected() {
        let fmt = Fmt { order: 1, date_sep: '/', time_sep: ':', dec: '.', am: "am".into(), pm: "pm".into(), base_year: 1950, year: 2026, mpd: DAY_MIN, mpw: WEEK_MIN };
        assert_eq!((fmt.time("1093:00"), fmt.time("08:60"), fmt.time("24:00"), fmt.time("05:30 pm")), (None, None, Some(1440), Some(1050)));
    }
    #[test] fn out_of_range_uids_get_new_ones() {
        let (p, text) = edit_tasks(|i| i < 2, "98", |v| if v == "1" { "4294967296".into() } else { "4294967295".into() });
        let back = read_mpx(&text, "x").unwrap();
        let uids: HashSet<u32> = back.tasks.iter().map(|t| t.uid).collect();
        assert_eq!((back.tasks.len(), uids.len()), (p.tasks.len(), back.tasks.len()));
        assert!(!uids.contains(&0) && uids.iter().all(|u| *u < back.next_uid));
    }
    #[test] fn text_is_written_in_a_code_page_that_holds_it() {
        let mut p = Project::sample(d(2026, 12, 4)); p.tasks[1].name = "Переезд офиса".into(); p.schedule();
        let bytes = write_mpx_bytes(&p).unwrap();
        assert!(bytes.starts_with(b"MPX,Microsoft Project for Windows,4.0,RU\r\n"));
        assert_eq!(read_mpx_bytes(&bytes, "x").unwrap().tasks[1].name, p.tasks[1].name);
        assert!(write_mpx_bytes(&Project::sample(d(2026, 12, 4))).unwrap().starts_with(b"MPX,Microsoft Project for Windows,4.0,ANSI\r\n"));
        p.tasks[2].name = "Ωμέγα".into();
        let e = write_mpx_bytes(&p).unwrap_err();
        assert!(e.contains('Ω') || e.contains('П'), "{e}");
    }
    #[test] fn blank_lines_and_byte_order_marks_before_the_header() {
        let p = Project::sample(d(2026, 12, 4));
        let (text, n) = (write_mpx(&p), p.tasks.len());
        assert_eq!(read_mpx_bytes(format!("\r\n  {text}").as_bytes(), "x").unwrap().tasks.len(), n);
        assert_eq!(read_mpx_bytes(format!("\u{feff}\n{text}").as_bytes(), "x").unwrap().tasks.len(), n);
        let mut le = vec![0xFF, 0xFE]; le.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
        assert_eq!(read_mpx_bytes(&le, "x").unwrap().tasks.len(), n);
        let mut ru = b"\r\n".to_vec(); ru.extend(write_mpx_bytes(&Project { name: "Проект".into(), ..p.clone() }).unwrap());
        assert_eq!(read_mpx_bytes(&ru, "x").unwrap().name, "Проект");
    }
}
