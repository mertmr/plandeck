//! MPX 4.0 files, the text exchange format of Microsoft Project 4.0 to 98 (still opened by
//! later versions), read and written the way MPXJ and Microsoft Project do.
//!
//! An MPX file is a list of comma separated records, one per line, each starting with its
//! record number: 10 currency, 11 defaults, 12 date and time settings, 20/25/26 base calendars
//! with their hours and exceptions, 30 the project header, 40/41 the resource field list, 50
//! resources (55/56/57 their calendars), 60/61 the task field list, 70 tasks (71 notes) and
//! 75 assignments. Files are ANSI (Windows-1252) or another code page the first line names:
//! use `read_mpx_bytes` / `write_mpx_bytes` for the bytes of a file.
//!
//! MPX has no deadlines, task calendars, effort driven or manual tasks, fixed work, material
//! or cost resources, status date or days per month; those are not written and come back as
//! their defaults. Dates are written without times (MPXJ's default date format), so times are
//! taken back from the calendars.

use crate::calendar::{at, normalize, standard_day};
use crate::model::*;
use crate::xmlio::span;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use std::collections::{BTreeMap, HashMap, HashSet};

const PRIORITIES: [&str; 10] = ["Lowest", "Very Low", "Lower", "Low", "Medium", "High", "Higher", "Very High", "Highest", "Do Not Level"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Task fields this module reads or writes, with their names in the text field list (60).
const TASK_FIELDS: &[(u32, &str)] = &[
    (1, "Name"),
    (2, "WBS"),
    (3, "Outline Level"),
    (4, "Text1"),
    (5, "Text2"),
    (6, "Text3"),
    (7, "Text4"),
    (8, "Text5"),
    (9, "Text6"),
    (10, "Text7"),
    (11, "Text8"),
    (12, "Text9"),
    (13, "Text10"),
    (20, "Work"),
    (30, "Cost"),
    (40, "Duration"),
    (41, "Baseline Duration"),
    (42, "Actual Duration"),
    (43, "Remaining Duration"),
    (44, "% Complete"),
    (50, "Start"),
    (51, "Finish"),
    (56, "Baseline Start"),
    (57, "Baseline Finish"),
    (58, "Actual Start"),
    (59, "Actual Finish"),
    (68, "Constraint Date"),
    (70, "Predecessors"),
    (74, "Unique ID Predecessors"),
    (80, "Fixed"),
    (81, "Milestone"),
    (82, "Critical"),
    (90, "ID"),
    (91, "Constraint Type"),
    (95, "Priority"),
    (98, "Unique ID"),
    (99, "Outline Number"),
    (120, "Summary"),
    (140, "Number1"),
    (141, "Number2"),
    (142, "Number3"),
    (143, "Number4"),
    (144, "Number5"),
];

/// Resource fields this module reads or writes, with their names in the text field list (40).
const RES_FIELDS: &[(u32, &str)] = &[
    (1, "Name"),
    (2, "Initials"),
    (3, "Group"),
    (40, "ID"),
    (41, "Max Units"),
    (42, "Standard Rate"),
    (44, "Cost Per Use"),
    (49, "Unique ID"),
];

// ---------------------------------------------------------------------------
// Character sets
// ---------------------------------------------------------------------------

/// Windows-1252 bytes 0x80..=0x9F (0xA0..=0xFF are the same as Unicode).
pub(crate) const CP1252: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
/// Bytes 0x80..=0xFF of the other code pages an MPX header can name.
pub(crate) const CP1251: &str = "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–—\u{98}™љ›њќћџ\u{a0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{ad}®Ї°±Ііґµ¶·ё№є»јЅѕїАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя";
const CP437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
const CP850: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u{ad}±‗¾¶§÷¸°¨·¹³²■\u{a0}";
const MAC_ROMAN: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

/// Characters of bytes 0x80..=0xFF in a code page an MPX header names (ANSI = 1252, RU = 1251,
/// 437, 850, MAC); None for one that isn't known.
fn high_chars(code_page: &str) -> Option<Vec<char>> {
    Some(match code_page {
        "ANSI" => CP1252.chars().chain((0xA0u8..=0xFF).map(char::from)).collect(),
        "RU" => CP1251.chars().collect(),
        "437" => CP437.chars().collect(),
        "850" => CP850.chars().collect(),
        "MAC" => MAC_ROMAN.chars().collect(),
        _ => return None,
    })
}

/// Text of an MPX file from its bytes, in the code page its first line names (ANSI = 1252,
/// 1251 for RU, 437, 850, MAC). UTF-8 text (with or without a byte order mark) is taken as
/// it is, as is UTF-16 with a byte order mark; Chinese (GB2312) files are not decoded.
fn decode(data: &[u8]) -> String {
    if data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]) {
        return crate::files::decode_text(data);
    }
    if let Some(rest) = data.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Ok(s) = std::str::from_utf8(data) {
        return s.to_string();
    }
    // the first line is the one with "MPX", after any blank lines
    let from = data.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(0);
    let first: Vec<u8> = data[from..].iter().take_while(|b| **b != b'\r' && **b != b'\n').copied().collect();
    let code_page = match first.get(3) {
        Some(&d) => first.split(|b| *b == d).nth(3).map(|f| String::from_utf8_lossy(f).trim().to_uppercase()).unwrap_or_default(),
        None => String::new(),
    };
    let high = high_chars(&code_page).or_else(|| high_chars("ANSI")).unwrap_or_default();
    data.iter().map(|&b| if b < 0x80 { b as char } else { high[(b - 0x80) as usize] }).collect()
}

/// Text of Windows-1252 bytes, the code page Excel's "CSV (Comma delimited)" uses on Windows.
pub fn decode_1252(data: &[u8]) -> String {
    let high: Vec<char> = CP1252.chars().chain((0xA0u8..=0xFF).map(char::from)).collect();
    data.iter().map(|&b| if b < 0x80 { b as char } else { high[(b - 0x80) as usize] }).collect()
}

/// Bytes of a text in a code page (see `high_chars`), or the characters it lacks.
fn encode(s: &str, code_page: &str) -> Result<Vec<u8>, Vec<char>> {
    let high: HashMap<char, u8> = high_chars(code_page).unwrap_or_default().into_iter().enumerate().map(|(i, c)| (c, 0x80 + i as u8)).collect();
    let mut out = Vec::with_capacity(s.len());
    let mut missing: Vec<char> = vec![];
    for c in s.chars() {
        match high.get(&c) {
            _ if c.is_ascii() => out.push(c as u8),
            Some(&b) => out.push(b),
            None if !missing.contains(&c) => missing.push(c),
            None => {}
        }
    }
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(missing)
    }
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// Split one record into its fields. A field may be quoted (needed when it holds the
/// delimiter or quotes); `""` inside quotes is a quote, and character 0x7F a line break.
fn split_record(line: &str, delim: char) -> Vec<String> {
    let mut out = vec![];
    let mut buf = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if !quoted && buf.trim().is_empty() {
                buf.clear();
                quoted = true;
            } else if quoted {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    buf.push('"');
                } else {
                    quoted = false;
                }
            } else {
                buf.push(c);
            }
        } else if c == delim && !quoted {
            out.push(std::mem::take(&mut buf));
        } else {
            buf.push(c);
        }
    }
    out.push(buf);
    out.into_iter().map(|f| f.replace('\u{7f}', "\n")).collect()
}

/// A duration: working minutes, or a share of the predecessor's duration (lags only).
enum Dur {
    Min(i64),
    Pct(f64),
}

/// Number, date and time formats of the file (records 10 and 12).
struct Fmt {
    /// 0 month-day-year, 1 day-month-year, 2 year-month-day.
    order: u8,
    date_sep: char,
    time_sep: char,
    am: String,
    pm: String,
    dec: char,
    /// Two-digit years are read in the hundred years from this one.
    base_year: i32,
    /// Year for dates written without one.
    year: i32,
    mpd: i64,
    mpw: i64,
}

impl Fmt {
    fn num(&self, s: &str) -> Option<f64> {
        let s = s.trim();
        // the decimal sign counts only within the number, not in a currency symbol ("kr.50.00")
        let chars: Vec<char> = s.chars().collect();
        let mut t = String::new();
        for (i, &c) in chars.iter().enumerate() {
            if c.is_ascii_digit() {
                t.push(c);
            } else if c == self.dec && !t.contains('.') {
                let leading = chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())
                    && !i.checked_sub(1).and_then(|j| chars.get(j)).is_some_and(|p| p.is_alphabetic());
                if !t.is_empty() || leading {
                    t.push('.');
                }
            }
        }
        let v: f64 = t.parse().ok().filter(|v: &f64| v.is_finite())?;
        Some(if s.contains('-') || s.starts_with('(') { -v } else { v })
    }
    fn int(&self, s: &str) -> Option<i64> {
        s.trim().parse::<i64>().ok().or_else(|| self.num(s).map(|v| v.round() as i64))
    }
    /// Units: "1" or "100%" are both 100 %.
    fn units(&self, s: &str) -> Option<f64> {
        self.num(s).map(|v| if s.contains('%') { v / 100.0 } else { v })
    }
    /// A rate such as "$50.00/h", per hour.
    fn rate(&self, s: &str) -> Option<f64> {
        let (v, unit) = match s.rsplit_once('/') {
            Some((v, u)) => (self.num(v)?, u.trim().to_lowercase()),
            None => (self.num(s)?, "h".to_string()),
        };
        let hours = match unit.as_str() {
            "m" | "min" | "mins" | "minute" | "minutes" => 1.0 / 60.0,
            "d" | "day" | "days" => self.mpd as f64 / 60.0,
            "w" | "wk" | "wks" | "week" | "weeks" => self.mpw as f64 / 60.0,
            "mo" | "mon" | "mons" | "month" | "months" => self.mpd as f64 * 20.0 / 60.0,
            "y" | "yr" | "yrs" | "year" | "years" => self.mpw as f64 * 52.0 / 60.0,
            _ => 1.0,
        };
        Some(v / hours)
    }
    /// "10d", "7.5h", "2 wks", "3ed" (elapsed), "50%"; no unit means days, '?' (estimated) is ignored.
    fn dur(&self, s: &str) -> Option<Dur> {
        let s = s.trim().trim_end_matches('?').trim();
        let split = s.find(|c: char| !(c.is_ascii_digit() || c == self.dec || c == '-' || c == '+' || c == ' ')).unwrap_or(s.len());
        let v = self.num(&s[..split])?;
        let unit = s[split..].trim().to_lowercase();
        let (elapsed, u) = match unit.strip_prefix('e') {
            Some(u) if !u.is_empty() => (true, u.to_string()),
            _ => (false, unit),
        };
        let per = match u.as_str() {
            "%" => return Some(Dur::Pct(v)),
            "m" | "min" | "mins" | "minute" | "minutes" => 1.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 60.0,
            "" | "d" | "dy" | "day" | "days" => {
                if elapsed {
                    1440.0
                } else {
                    self.mpd as f64
                }
            }
            "w" | "wk" | "wks" | "week" | "weeks" => {
                if elapsed {
                    10080.0
                } else {
                    self.mpw as f64
                }
            }
            "mo" | "mon" | "mons" | "month" | "months" => {
                if elapsed {
                    30.0 * 1440.0
                } else {
                    self.mpd as f64 * 20.0
                }
            }
            "y" | "yr" | "yrs" | "year" | "years" => {
                if elapsed {
                    365.0 * 1440.0
                } else {
                    self.mpw as f64 * 52.0
                }
            }
            _ => return None,
        };
        let min = v * per;
        // elapsed time runs through nights and weekends: count only its working share
        let min = if elapsed { min * self.mpw as f64 / 10080.0 } else { min };
        Some(Dur::Min(span(min)))
    }
    fn minutes(&self, s: &str) -> Option<i64> {
        match self.dur(s)? {
            Dur::Min(m) => Some(m),
            Dur::Pct(_) => None,
        }
    }
    /// A time of day ("08:00 am", "17:00", "8:00PM") in minutes from midnight.
    fn time(&self, s: &str) -> Option<u16> {
        let s = s.trim().to_lowercase();
        let (s, pm) = if !self.pm.is_empty() && s.ends_with(&self.pm) {
            (s[..s.len() - self.pm.len()].trim().to_string(), Some(true))
        } else if !self.am.is_empty() && s.ends_with(&self.am) {
            (s[..s.len() - self.am.len()].trim().to_string(), Some(false))
        } else {
            (s, None)
        };
        let mut parts = s.split(self.time_sep);
        let h: u16 = parts.next()?.trim().parse().ok()?;
        let m: u16 = parts.next().map(|m| m.trim().parse().ok()).unwrap_or(Some(0))?;
        let h = match pm {
            Some(true) => h % 12 + 12,
            Some(false) => h % 12,
            None => h,
        };
        if m >= 60 || h > 24 {
            return None;
        }
        (h * 60 + m <= 1440).then_some(h * 60 + m)
    }
    /// A date with an optional time, in the date order, separators and formats of the file.
    fn date(&self, s: &str) -> Option<(NaiveDate, Option<u16>)> {
        let s = s.trim().to_lowercase();
        if s.is_empty() || s == "na" {
            return None;
        }
        let mut parts: Vec<String> = vec![];
        let mut time: Option<String> = None;
        for tok in s.split_whitespace() {
            let tok = tok.trim_matches(',');
            if (tok == self.am || tok == self.pm) && !tok.is_empty() {
                if let Some(t) = time.as_mut() {
                    t.push_str(tok);
                }
                continue;
            }
            if time.is_none() && tok.contains(self.time_sep) && (self.time_sep != self.date_sep || !parts.is_empty()) {
                time = Some(tok.to_string());
                continue;
            }
            if tok.chars().all(|c| c.is_alphabetic()) && tok.get(..3).is_some_and(|x| WEEKDAYS.contains(&x) && !MONTHS.contains(&x)) {
                continue;
            }
            parts.extend(tok.split(self.date_sep).map(|p| p.trim_matches('\'').to_string()).filter(|p| !p.is_empty()));
        }
        let month_name = parts.iter().find_map(|p| MONTHS.iter().position(|m| p.len() >= 3 && p.starts_with(m)).map(|i| i as u32 + 1));
        let nums: Vec<&String> = parts.iter().filter(|p| p.chars().all(|c| c.is_ascii_digit())).collect();
        let n = |i: usize| nums.get(i).and_then(|p| p.parse::<u32>().ok());
        let year = |p: Option<&&String>| -> Option<i32> {
            let p = p?;
            let y: i32 = p.parse().ok()?;
            Some(if p.len() <= 2 {
                let y = self.base_year - self.base_year.rem_euclid(100) + y;
                if y < self.base_year {
                    y + 100
                } else {
                    y
                }
            } else {
                y
            })
        };
        let (y, m, d) = match (month_name, nums.len()) {
            (Some(m), 2) if self.order == 2 => (year(nums.first())?, m, n(1)?),
            (Some(m), 2) => (year(nums.get(1))?, m, n(0)?),
            (Some(m), 1) => (self.year, m, n(0)?),
            (None, 3..) => match self.order {
                0 => (year(nums.get(2))?, n(0)?, n(1)?),
                2 => (year(nums.first())?, n(1)?, n(2)?),
                _ => (year(nums.get(2))?, n(1)?, n(0)?),
            },
            (None, 2) => match self.order {
                1 => (self.year, n(1)?, n(0)?),
                _ => (self.year, n(0)?, n(1)?),
            },
            _ => return None,
        };
        let date = NaiveDate::from_ymd_opt(y, m, d).filter(|d| crate::model::date_in_range(*d))?;
        Some((date, time.and_then(|t| self.time(&t))))
    }
}

/// A calendar as it appears in the file (record 20 or 55 and the ones after it).
#[derive(Default)]
struct RawCal {
    name: String,
    /// Day types Sunday to Saturday: 0 nonworking, 1 working, 2 as the base calendar.
    days: [i64; 7],
    hours: [Option<Vec<String>>; 7],
    exceptions: Vec<Vec<String>>,
}

#[derive(Default)]
struct RawRes {
    fields: Vec<String>,
    cal: Option<RawCal>,
}

#[derive(Default)]
struct RawTask {
    fields: Vec<String>,
    notes: String,
    assignments: Vec<Vec<String>>,
}

/// Working periods from (from, to) time pairs; "12:00 am" ends a day at midnight.
fn read_periods(fmt: &Fmt, f: &[String]) -> Periods {
    let mut out = vec![];
    for pair in f.chunks(2) {
        let (Some(a), Some(b)) = (pair.first().and_then(|x| fmt.time(x)), pair.get(1).and_then(|x| fmt.time(x))) else { continue };
        let b = if b == 0 { 1440 } else { b };
        if b > a {
            out.push((a, b));
        }
    }
    normalize(&mut out);
    out
}

fn build_calendar(fmt: &Fmt, raw: &RawCal, uid: u32, name: &str, base: Option<u32>) -> WorkCalendar {
    let mut cal = WorkCalendar { uid, name: name.to_string(), base, week: Default::default(), exceptions: vec![] };
    let std = WorkCalendar::standard(0);
    for d in 0..7 {
        cal.week[d] = match raw.days[d] {
            0 => Some(vec![]),
            1 => {
                let p = raw.hours[d].as_ref().map(|h| read_periods(fmt, h)).unwrap_or_default();
                Some(if p.is_empty() { standard_day() } else { p })
            }
            // "as the base calendar": a base calendar has none, so the standard week applies
            _ if base.is_none() => std.week[d].clone(),
            _ => None,
        };
    }
    for e in &raw.exceptions {
        let Some((from, _)) = e.first().and_then(|x| fmt.date(x)) else { continue };
        let to = e.get(1).and_then(|x| fmt.date(x)).map(|x| x.0).unwrap_or(from).max(from);
        let working = e.get(2).is_some_and(|w| w.trim() == "1" || w.trim().eq_ignore_ascii_case("yes"));
        let periods = if working {
            let p = read_periods(fmt, e.get(3..).unwrap_or(&[]));
            if p.is_empty() {
                standard_day()
            } else {
                p
            }
        } else {
            vec![]
        };
        cal.exceptions.push(CalException { name: "Exception".into(), from, to, periods });
    }
    cal.exceptions.sort_by_key(|e| e.from);
    cal
}

/// Positions of the fields in the records of a field list (41/61 numbers, else 40/60 names).
fn field_positions(numeric: &Option<Vec<String>>, text: &Option<Vec<String>>, names: &[(u32, &str)]) -> HashMap<u32, usize> {
    let mut out = HashMap::new();
    if let Some(list) = numeric {
        for (i, f) in list.iter().enumerate() {
            if let Ok(n) = f.trim().parse::<u32>() {
                out.entry(n).or_insert(i);
            }
        }
    } else if let Some(list) = text {
        for (i, f) in list.iter().enumerate() {
            if let Some((n, _)) = names.iter().find(|(_, name)| name.eq_ignore_ascii_case(f.trim())) {
                out.entry(*n).or_insert(i);
            }
        }
    }
    out
}

fn yes(s: &str) -> bool {
    let s = s.trim();
    s.eq_ignore_ascii_case("yes") || s == "1" || s.eq_ignore_ascii_case("true")
}

/// Read an MPX file from its bytes (see `decode` for the character sets understood).
pub fn read_mpx_bytes(data: &[u8], fallback_name: &str) -> Result<Project, String> {
    read_mpx(&decode(data), fallback_name)
}

/// Read an MPX file. Tasks, links (with type and lag), constraints, priority, notes, progress,
/// baselines, Text1-10 and Number1-5 values, resources, assignments and calendars (base and
/// resource calendars) are read; the result is scheduled the way `read_mspdi` schedules.
pub fn read_mpx(text: &str, fallback_name: &str) -> Result<Project, String> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with("MPX") {
        return Err("This is not an MPX file (it does not start with \"MPX\").".into());
    }
    let delim = text[3..].chars().next().filter(|c| *c != '\r' && *c != '\n').unwrap_or(',');
    let today = chrono::Local::now().date_naive();
    let mut fmt = Fmt {
        order: 1,
        date_sep: '/',
        time_sep: ':',
        am: "am".into(),
        pm: "pm".into(),
        dec: '.',
        base_year: today.year() - 80,
        year: today.year(),
        mpd: DAY_MIN,
        mpw: WEEK_MIN,
    };
    let mut currency = String::new();
    let mut defaults: Vec<String> = vec![];
    let mut header: Vec<String> = vec![];
    let mut base_cals: Vec<RawCal> = vec![];
    let mut resources: Vec<RawRes> = vec![];
    let mut tasks: Vec<RawTask> = vec![];
    let (mut res_num, mut res_text, mut task_num, mut task_text) = (None, None, None, None);
    for line in text.split(['\r', '\n']).skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let mut f = split_record(line, delim);
        let Ok(rec) = f[0].trim().parse::<u32>() else { continue };
        f.remove(0);
        let get = |i: usize| f.get(i).map(|s| s.trim()).unwrap_or("");
        match rec {
            10 => {
                currency = get(0).to_string();
                if let Some(c) = get(4).chars().next() {
                    fmt.dec = c;
                }
            }
            11 => defaults = f,
            12 => {
                if let Ok(o) = get(0).parse::<u8>() {
                    fmt.order = o.min(2);
                }
                if let Some(c) = f.get(3).and_then(|s| s.chars().next()) {
                    fmt.date_sep = c;
                }
                if let Some(c) = f.get(4).and_then(|s| s.chars().next()) {
                    fmt.time_sep = c;
                }
                fmt.am = get(5).to_lowercase();
                fmt.pm = get(6).to_lowercase();
            }
            20 | 55 => {
                let mut c = RawCal { name: get(0).to_string(), ..Default::default() };
                for d in 0..7 {
                    c.days[d] = get(d + 1).parse().unwrap_or(if rec == 20 { 1 } else { 2 });
                }
                if rec == 20 {
                    base_cals.push(c);
                } else if let Some(r) = resources.last_mut() {
                    r.cal = Some(c);
                }
            }
            25 | 56 => {
                let cal = if rec == 25 { base_cals.last_mut() } else { resources.last_mut().and_then(|r| r.cal.as_mut()) };
                if let (Some(c), Ok(day)) = (cal, get(0).parse::<usize>()) {
                    if (1..=7).contains(&day) {
                        c.hours[day - 1] = Some(f[1..].to_vec());
                    }
                }
            }
            26 | 57 => {
                let cal = if rec == 26 { base_cals.last_mut() } else { resources.last_mut().and_then(|r| r.cal.as_mut()) };
                if let Some(c) = cal {
                    c.exceptions.push(f);
                }
            }
            30 => header = f,
            40 => res_text = Some(f),
            41 => res_num = Some(f),
            50 => resources.push(RawRes { fields: f, cal: None }),
            60 => task_text = Some(f),
            61 => task_num = Some(f),
            70 => tasks.push(RawTask { fields: f, ..Default::default() }),
            71 => {
                if let Some(t) = tasks.last_mut() {
                    t.notes = f.join(&delim.to_string());
                }
            }
            75 => {
                if let Some(t) = tasks.last_mut() {
                    t.assignments.push(f);
                }
            }
            _ => {}
        }
    }
    if !tasks.is_empty() && task_num.is_none() && task_text.is_none() {
        return Err("This MPX file has no task field list (record 60 or 61).".into());
    }
    let tpos = field_positions(&task_num, &task_text, TASK_FIELDS);
    let rpos = field_positions(&res_num, &res_text, RES_FIELDS);
    let tf = |t: &RawTask, id: u32| -> String { tpos.get(&id).and_then(|&i| t.fields.get(i)).map(|s| s.trim().to_string()).unwrap_or_default() };
    let rf = |r: &RawRes, id: u32| -> String { rpos.get(&id).and_then(|&i| r.fields.get(i)).map(|s| s.trim().to_string()).unwrap_or_default() };
    let hget = |i: usize| header.get(i).map(|s| s.trim().to_string()).unwrap_or_default();

    // Durations are kept in working minutes; these say how many make a day and a week.
    let dnum = |i: usize| defaults.get(i).and_then(|s| fmt.num(s));
    let mpd = dnum(3).map(|h| (h * 60.0).round() as i64).filter(|m| (60..=1440).contains(m)).unwrap_or(DAY_MIN);
    let mpw = dnum(4).map(|h| (h * 60.0).round() as i64).filter(|m| (60..=10080).contains(m)).unwrap_or(mpd * 5);
    fmt.mpd = mpd;
    fmt.mpw = mpw;
    if let Some((d, _)) = fmt.date(&hget(4)) {
        fmt.year = d.year();
    }

    // calendars first: dates without a time take theirs from the project calendar
    let mut calendars: Vec<WorkCalendar> = vec![];
    for (i, c) in base_cals.iter().enumerate() {
        let name = if c.name.is_empty() { format!("Calendar {}", i + 1) } else { c.name.clone() };
        calendars.push(build_calendar(&fmt, c, i as u32 + 1, &name, None));
    }
    if calendars.is_empty() {
        calendars.push(WorkCalendar::standard(1));
    }
    let base_names: Vec<(String, u32)> = calendars.iter().map(|c| (c.name.clone(), c.uid)).collect();
    let by_name = |name: &str| -> Option<u32> {
        base_names.iter().find(|c| c.0 == name).or_else(|| base_names.iter().find(|c| c.0.eq_ignore_ascii_case(name))).map(|c| c.1)
    };
    let calendar_uid = by_name(&hget(3)).unwrap_or(calendars[0].uid);
    let pcal = Cal::resolve(&calendars, calendar_uid);
    let start_at = |s: &str| fmt.date(s).map(|(d, t)| t.map(|m| at(d, m)).unwrap_or_else(|| pcal.day_start(d)));
    let end_at = |s: &str| fmt.date(s).map(|(d, t)| t.map(|m| at(d, m)).unwrap_or_else(|| pcal.day_end(d)));

    // the project summary task (outline level 0) is not a task of the plan
    let is_task0 = |t: &RawTask| {
        let lvl = tf(t, 3);
        lvl == "0" || (lvl.is_empty() && fmt.int(&tf(t, 98)) == Some(0))
    };
    let first_task = tasks.iter().filter(|t| !is_task0(t)).filter_map(|t| fmt.date(&tf(t, 50))).map(|d| d.0).min();
    let start = match (fmt.date(&hget(4)).map(|d| d.0), first_task) {
        (Some(a), Some(b)) => a.min(b),
        (a, b) => a.or(b).unwrap_or(today),
    };
    let mut proj = Project::new_blank(start);
    proj.start = start;
    proj.calendars = calendars;
    proj.calendar_uid = calendar_uid;
    proj.minutes_per_day = mpd;
    proj.minutes_per_week = mpw;
    proj.source = "MPX".into();
    if !currency.is_empty() {
        proj.currency = currency;
    }
    let task0_name = tasks.iter().find(|t| is_task0(t)).map(|t| tf(t, 1)).unwrap_or_default();
    proj.name = [hget(0), task0_name, fallback_name.to_string()].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
    proj.manager = hget(2);

    // custom fields: the Text1-10 and Number1-5 columns that hold something
    let mut custom: Vec<u32> = vec![];
    for f in (4..=13).chain(140..=144) {
        let numeric = f >= 140;
        if tasks.iter().filter(|t| !is_task0(t)).any(|t| {
            let v = tf(t, f);
            !v.is_empty() && (!numeric || fmt.num(&v).is_some_and(|n| n != 0.0))
        }) {
            let field = TASK_FIELDS.iter().find(|(n, _)| *n == f).map(|(_, name)| name.to_string()).unwrap_or_default();
            let id = task_field_id(&field).map(|i| 0x0B40_0000 + i as u32).unwrap_or(0);
            custom.push(f);
            proj.custom_fields.push(CustomField { name: field.clone(), field, field_id: id, numeric });
        }
    }

    let mut file_starts: HashMap<u32, NaiveDateTime> = HashMap::new();
    let mut id_uid: HashMap<i64, u32> = HashMap::new();
    let mut rel_text: Vec<(usize, String, bool)> = vec![];
    // actual dates written without a time: (task, actual start, actual finish)
    let mut actual_days: Vec<(usize, Option<NaiveDate>, Option<NaiveDate>)> = vec![];
    // baselines: (task, start, finish, baseline duration)
    let mut baselines: Vec<(usize, (NaiveDate, Option<u16>), (NaiveDate, Option<u16>), Option<i64>)> = vec![];
    let mut raw_of: Vec<usize> = vec![];
    let mut used: HashSet<u32> = HashSet::new();
    // tasks without a usable unique id (from 1 to 2^31 - 1, as Microsoft Project's) get new ones
    let valid_uid = |u: &i64| (1..=i32::MAX as i64).contains(u);
    let mut fresh = tasks.iter().filter_map(|t| fmt.int(&tf(t, 98))).filter(valid_uid).max().unwrap_or(0) as u32 + 1;
    let mut next_id = if tasks.first().is_some_and(|t| is_task0(t)) { 0 } else { 1 };
    for (k, t) in tasks.iter().enumerate() {
        let id = fmt.int(&tf(t, 90)).unwrap_or(next_id);
        next_id = id + 1;
        if is_task0(t) {
            continue;
        }
        let name = tf(t, 1);
        if name.is_empty() && tf(t, 40).is_empty() && tf(t, 50).is_empty() {
            continue; // a blank row
        }
        let uid = match fmt.int(&tf(t, 98)).filter(|u| valid_uid(u) && !used.contains(&(*u as u32))) {
            Some(u) => u as u32,
            None => {
                fresh += 1;
                fresh - 1
            }
        };
        used.insert(uid);
        let st = start_at(&tf(t, 50));
        let fin = end_at(&tf(t, 51));
        let dur = match (fmt.minutes(&tf(t, 40)), st, fin) {
            (Some(d), _, _) => d.max(0),
            (None, Some(a), Some(b)) => pcal.work_between(a, b).max(0),
            _ => 0,
        };
        let mut task = Task::new(uid, &name, dur);
        task.level = fmt.int(&tf(t, 3)).unwrap_or(1).max(1) as u32;
        task.percent = fmt.num(&tf(t, 44)).unwrap_or(0.0).round().clamp(0.0, 100.0) as u8;
        task.milestone = yes(&tf(t, 81));
        task.notes = t.notes.clone();
        task.task_type = if yes(&tf(t, 80)) { TaskType::FixedDuration } else { TaskType::FixedUnits };
        let pr = tf(t, 95);
        task.priority = match PRIORITIES.iter().position(|n| n.eq_ignore_ascii_case(&pr)) {
            Some(i) => (i as u32 + 1) * 100,
            None => fmt.int(&pr).filter(|v| (0..=1000).contains(v)).unwrap_or(500) as u32,
        };
        let ct = tf(t, 91);
        task.constraint_type = match ConstraintType::ALL.iter().find(|c| c.label().eq_ignore_ascii_case(&ct)) {
            Some(c) => *c,
            None => ConstraintType::from_ms(fmt.int(&ct).unwrap_or(0)),
        };
        if task.constraint_type.needs_date() {
            let cd = tf(t, 68);
            task.constraint = if task.constraint_type.on_finish() { end_at(&cd) } else { start_at(&cd) };
        }
        let (a_s, a_f) = (fmt.date(&tf(t, 58)), fmt.date(&tf(t, 59)));
        task.actual_start = a_s.and_then(|(d, m)| m.map(|m| at(d, m)));
        task.actual_finish = a_f.and_then(|(d, m)| m.map(|m| at(d, m)));
        let day_only = (a_s.filter(|x| x.1.is_none()).map(|x| x.0), a_f.filter(|x| x.1.is_none() && a_s.is_some()).map(|x| x.0));
        if day_only.0.is_some() || day_only.1.is_some() {
            actual_days.push((proj.tasks.len(), day_only.0, day_only.1));
        }
        if let (Some(bs), Some(bf)) = (fmt.date(&tf(t, 56)), fmt.date(&tf(t, 57))) {
            baselines.push((proj.tasks.len(), bs, bf, fmt.minutes(&tf(t, 41))));
        }
        if let Some(st) = st {
            file_starts.insert(uid, st);
        }
        let by_uid = !tf(t, 74).is_empty();
        let rels = if by_uid { tf(t, 74) } else { tf(t, 70) };
        if !rels.is_empty() {
            rel_text.push((proj.tasks.len(), rels, by_uid));
        }
        if !custom.is_empty() {
            task.custom = custom
                .iter()
                .map(|&f| {
                    let v = tf(t, f);
                    match (f >= 140, fmt.num(&v)) {
                        (true, Some(n)) if n != 0.0 => fmt_custom_number(n),
                        (true, _) => String::new(),
                        _ => v,
                    }
                })
                .collect();
        }
        id_uid.insert(id, uid);
        raw_of.push(k);
        proj.tasks.push(task);
    }
    let uid_set: HashSet<u32> = proj.tasks.iter().map(|t| t.uid).collect();
    let mut pct_lags: Vec<(usize, usize, f64)> = vec![];
    for (ti, txt, by_uid) in rel_text {
        for r in txt.split(delim) {
            let r = r.trim();
            let digits = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
            let Ok(n) = r[..digits].parse::<i64>() else { continue };
            let pred = if by_uid { u32::try_from(n).ok().filter(|u| uid_set.contains(u)) } else { id_uid.get(&n).copied() };
            let Some(pred) = pred else { continue };
            let rest = &r[digits..];
            let (kind, rest) = match rest.get(..2).map(|k| k.to_ascii_uppercase()) {
                Some(k) if ["FS", "SS", "FF", "SF"].contains(&k.as_str()) => {
                    (LinkType::ALL.into_iter().find(|t| t.label() == k).unwrap_or(LinkType::FS), &rest[2..])
                }
                _ => (LinkType::FS, rest),
            };
            // a repeated predecessor is ignored, its % lag too
            if proj.tasks[ti].preds.iter().any(|l| l.pred == pred) {
                continue;
            }
            let lag = match fmt.dur(rest.trim().trim_start_matches('+')) {
                Some(Dur::Min(m)) if !rest.trim().is_empty() => m,
                Some(Dur::Pct(p)) => {
                    pct_lags.push((ti, proj.tasks[ti].preds.len(), p));
                    0
                }
                _ => 0,
            };
            proj.tasks[ti].preds.push(Link { pred, kind, lag });
        }
    }
    // a % lag is a share of the predecessor's duration
    let durs: HashMap<u32, i64> = proj.tasks.iter().map(|t| (t.uid, t.duration)).collect();
    for (ti, li, pct) in pct_lags {
        let link = &mut proj.tasks[ti].preds[li];
        link.lag = span(durs.get(&link.pred).copied().unwrap_or(0) as f64 * pct / 100.0);
    }
    proj.normalize_levels();
    for t in proj.tasks.iter_mut() {
        t.preds.retain(|l| uid_set.contains(&l.pred));
    }
    // remove loops defensively
    proj.drop_direct_cycles();

    // resources (MPX only has work resources) and their calendars
    let mut res_id: HashMap<i64, u32> = HashMap::new();
    let mut next_res = 1i64;
    for r in &resources {
        let id = fmt.int(&rf(r, 40)).unwrap_or(next_res);
        next_res = id + 1;
        let uid = fmt.int(&rf(r, 49)).unwrap_or(id);
        let name = rf(r, 1);
        if !valid_uid(&uid) || name.is_empty() || proj.resources.iter().any(|x| x.uid == uid as u32) {
            continue;
        }
        let mut res = Resource::new(uid as u32, &name);
        let ini = rf(r, 2);
        if !ini.is_empty() {
            res.initials = ini;
        }
        res.group = rf(r, 3);
        res.max_units = fmt.units(&rf(r, 41)).unwrap_or(1.0);
        res.rate = fmt.rate(&rf(r, 42)).unwrap_or(0.0);
        res.cost_per_use = fmt.num(&rf(r, 44)).unwrap_or(0.0);
        if let Some(c) = &r.cal {
            let base = by_name(&c.name).unwrap_or(calendar_uid);
            let cuid = proj.alloc_cal_uid();
            let cal = build_calendar(&fmt, c, cuid, &name, Some(base));
            proj.calendars.push(cal);
            res.calendar = Some(cuid);
        }
        res_id.insert(id, res.uid);
        proj.resources.push(res);
    }
    let res_uids: HashSet<u32> = proj.resources.iter().map(|r| r.uid).collect();
    for (row, &k) in raw_of.iter().enumerate() {
        for a in &tasks[k].assignments {
            let get = |i: usize| a.get(i).map(|s| s.trim()).unwrap_or("");
            let by_uid = fmt.int(get(12)).and_then(|u| u32::try_from(u).ok()).filter(|u| res_uids.contains(u));
            let Some(ru) = by_uid.or_else(|| fmt.int(get(0)).and_then(|id| res_id.get(&id).copied())) else { continue };
            let t = &mut proj.tasks[row];
            if t.has_resource(ru) {
                continue;
            }
            let units = fmt.units(get(1)).unwrap_or(1.0).max(0.0);
            let work = fmt.minutes(get(2)).unwrap_or_else(|| span(t.duration as f64 * units));
            t.assignments.push(Assignment::new(ru, units, work));
        }
    }
    proj.next_uid = proj.tasks.iter().map(|t| t.uid).max().unwrap_or(0) + 1;
    proj.next_res_uid = proj.resources.iter().map(|r| r.uid).max().unwrap_or(0) + 1;

    // Actual dates written without a time get the time the schedule gives them on that day
    // (a finished milestone stays at the end of the day its predecessor ended).
    proj.schedule();
    for &(i, s, _) in &actual_days {
        if let Some(d) = s {
            let t = &proj.tasks[i];
            let when = if t.start.date() == d { t.start } else { proj.task_calendar(t).day_start(d) };
            proj.tasks[i].actual_start = Some(when);
        }
    }
    proj.schedule();
    for &(i, _, f) in &actual_days {
        if let Some(d) = f {
            let t = &proj.tasks[i];
            let when = if t.finish.date() == d { t.finish } else { proj.task_calendar(t).day_end(d) };
            proj.tasks[i].actual_finish = Some(when);
        }
    }
    proj.schedule();
    for (i, (bs, bt), (bf, ft), bdur) in baselines {
        let t = &proj.tasks[i];
        let cal = proj.task_calendar(t);
        let zero = bdur == Some(0) || (bdur.is_none() && bs == bf && t.duration == 0);
        let start = match bt {
            Some(m) => at(bs, m),
            None if zero && t.start.date() == bs => t.start,
            None if zero && !t.preds.is_empty() => cal.day_end(bs),
            None => cal.day_start(bs),
        };
        let finish = match ft {
            Some(m) => at(bf, m),
            None if zero => start,
            None => cal.day_end(bf),
        };
        proj.tasks[i].baseline = Some((start, finish.max(start)));
    }
    for t in proj.tasks.iter_mut() {
        if t.summary {
            t.milestone = false;
        }
    }
    proj.keep_file_starts(&file_starts);
    Ok(proj)
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// A field as MPXWriter writes it: quoted when it holds a quote or the delimiter, line
/// breaks as character 0x7F.
fn quote(v: &str) -> String {
    let v = v.replace("\r\n", "\u{7f}").replace(['\r', '\n'], "\u{7f}");
    if v.contains('"') {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else if v.contains(',') {
        format!("\"{v}\"")
    } else {
        v
    }
}

fn record(s: &mut String, n: u32, fields: &[String]) {
    let mut end = fields.len();
    while end > 0 && fields[end - 1].is_empty() {
        end -= 1;
    }
    s.push_str(&n.to_string());
    for f in &fields[..end] {
        s.push(',');
        s.push_str(&quote(f));
    }
    s.push_str("\r\n");
}

/// Exact duration text: days when they come out in two decimals, else hours, else minutes.
fn dur_text(min: i64, mpd: i64) -> String {
    let a = min.abs();
    if a == 0 {
        "0d".into()
    } else if (a * 100) % mpd.max(1) == 0 {
        format!("{}d", fmt_num(min as f64 / mpd as f64))
    } else if (a * 100) % 60 == 0 {
        format!("{}h", fmt_num(min as f64 / 60.0))
    } else {
        format!("{min}m")
    }
}

fn work_text(min: i64) -> String {
    if (min * 100) % 60 == 0 {
        format!("{}h", fmt_num(min as f64 / 60.0))
    } else {
        format!("{min}m")
    }
}

fn date_text(d: NaiveDateTime) -> String {
    d.format("%d/%m/%Y").to_string()
}

/// Times as "08:00 am" (12-hour clock, as record 12 declares); midnight is "12:00 am".
fn time_text(m: u16) -> String {
    let h = (m / 60) % 24;
    let (h12, ap) = match h {
        0 => (12, "am"),
        1..=11 => (h, "am"),
        12 => (12, "pm"),
        _ => (h - 12, "pm"),
    };
    format!("{:02}:{:02} {}", h12, m % 60, ap)
}

fn yes_no(b: bool) -> String {
    if b { "Yes" } else { "No" }.into()
}

/// Day, hours and exception records of a calendar (20/25/26 or 55/56/57). `week` holds the
/// days the calendar sets; the others are "as the base calendar" (resource calendars only).
fn write_calendar(s: &mut String, base: bool, name: &str, week: &[Option<Periods>; 7], exceptions: &[CalException]) {
    let (rc, rh, re) = if base { (20, 25, 26) } else { (55, 56, 57) };
    let mut f = vec![name.to_string()];
    for w in week {
        f.push(
            match w {
                Some(p) if p.is_empty() => "0",
                Some(_) => "1",
                None => "2",
            }
            .into(),
        );
    }
    record(s, rc, &f);
    let times = |p: &Periods| -> Vec<String> { p.iter().take(3).flat_map(|&(a, b)| [time_text(a), time_text(b)]).collect() };
    for (d, w) in week.iter().enumerate() {
        if let Some(p) = w {
            let mut f = vec![(d + 1).to_string()];
            f.extend(times(p));
            record(s, rh, &f);
        }
    }
    // Microsoft Project ignores exceptions that are not in date order
    let mut ex: Vec<&CalException> = exceptions.iter().collect();
    ex.sort_by_key(|e| e.from);
    for e in ex {
        // four-digit years, as record 12 declares, so a holiday in 2046 doesn't read back as 1946
        let mut f = vec![e.from.format("%d/%m/%Y").to_string(), e.to.format("%d/%m/%Y").to_string(), if e.working() { "1" } else { "0" }.to_string()];
        f.extend(times(&e.periods));
        record(s, re, &f);
    }
}

/// The work week and exceptions of calendar `uid` with its base calendars folded in, up to
/// (not including) the first base for which `stop` holds, which is returned too.
fn flatten(cals: &[WorkCalendar], uid: u32, stop: &dyn Fn(u32) -> bool) -> ([Option<Periods>; 7], Vec<CalException>, Option<u32>) {
    let mut chain: Vec<&WorkCalendar> = vec![];
    let mut anchor = None;
    let mut cur = cals.iter().find(|c| c.uid == uid);
    while let Some(c) = cur {
        if chain.iter().any(|x| x.uid == c.uid) {
            break;
        }
        chain.push(c);
        match c.base {
            Some(b) if stop(b) => {
                anchor = Some(b);
                break;
            }
            Some(b) => cur = cals.iter().find(|x| x.uid == b),
            None => break,
        }
    }
    let mut week: [Option<Periods>; 7] = Default::default();
    for (d, w) in week.iter_mut().enumerate() {
        *w = chain.iter().find_map(|c| c.week[d].clone());
    }
    let exceptions = if chain.len() <= 1 {
        chain.first().map(|c| c.exceptions.clone()).unwrap_or_default()
    } else {
        // exceptions of a derived calendar win over those of its base
        let mut days: BTreeMap<NaiveDate, Periods> = BTreeMap::new();
        for c in chain.iter().rev() {
            for e in &c.exceptions {
                let mut d = e.from;
                while d <= e.to.min(e.from + Duration::days(366 * 20)) {
                    days.insert(d, e.periods.clone());
                    d += Duration::days(1);
                }
            }
        }
        let mut out: Vec<CalException> = vec![];
        for (d, p) in days {
            match out.last_mut() {
                Some(e) if e.periods == p && e.to.succ_opt() == Some(d) => e.to = d,
                _ => out.push(CalException { name: "Exception".into(), from: d, to: d, periods: p }),
            }
        }
        out
    };
    (week, exceptions, anchor)
}

/// The bytes of an MPX file: `write_mpx` in Windows-1252 (ANSI), or in the first other code
/// page MPX knows that has every character of the plan (Cyrillic text is written as RU). A
/// plan with characters no code page has (say Cyrillic and Greek together) is not written, as
/// they would be lost; the error names them.
pub fn write_mpx_bytes(p: &Project) -> Result<Vec<u8>, String> {
    let text = write_mpx(p);
    let body = text.split_once('\n').map_or("", |(_, b)| b);
    let mut missing: Vec<char> = vec![];
    for code_page in ["ANSI", "RU", "850", "437", "MAC"] {
        match encode(body, code_page) {
            Ok(mut b) => {
                let mut out = format!("MPX,Microsoft Project for Windows,4.0,{code_page}\r\n").into_bytes();
                out.append(&mut b);
                return Ok(out);
            }
            // the code page that lacks the fewest characters names them
            Err(m) if missing.is_empty() || m.len() < missing.len() => missing = m,
            Err(_) => {}
        }
    }
    let shown: String = missing.iter().take(10).map(|c| format!(" {c}")).collect();
    Err(format!(
        "This plan can't be saved as MPX: an MPX file can't hold some of its characters ({}{}). Save it as a PlanDeck file or Project XML (.xml) instead, or change those characters.",
        shown.trim_start(),
        if missing.len() > 10 { " ..." } else { "" }
    ))
}

/// The project as an MPX 4.0 file, in the formats MPXJ's MPXWriter uses (English, dates as
/// dd/mm/yyyy without times, 12-hour clock).
pub fn write_mpx(p: &Project) -> String {
    let mut s = String::from("MPX,Microsoft Project for Windows,4.0,ANSI\r\n");
    let cur = if p.currency.is_empty() { "$" } else { p.currency.as_str() };
    let money = |v: f64| {
        let cents = (v * 100.0).round() as i64;
        format!("{}{cur}{}.{:02}", if cents < 0 { "-" } else { "" }, cents.unsigned_abs() / 100, cents.unsigned_abs() % 100)
    };
    let pcal = p.calendar();
    record(&mut s, 10, &[cur.into(), "1".into(), "2".into(), ",".into(), ".".into()]);
    let hpd = format!("{:.2}", p.minutes_per_day as f64 / 60.0);
    let hpw = format!("{:.2}", p.minutes_per_week as f64 / 60.0);
    let zero_rate = format!("{}/h", money(0.0));
    record(&mut s, 11, &["2".into(), "0".into(), "1".into(), hpd, hpw, zero_rate.clone(), zero_rate, "1".into(), "1".into()]);
    let day_start = pcal.day_start(p.start);
    let ds = (day_start.hour() * 60 + day_start.minute()).to_string();
    record(&mut s, 12, &["1".into(), "0".into(), ds, "/".into(), ":".into(), "am".into(), "pm".into(), "20".into(), "20".into()]);

    // Resource calendars go with their resource (55); every other calendar is a base calendar.
    let res_cals: HashSet<u32> = p
        .resources
        .iter()
        .filter_map(|r| r.calendar)
        .filter(|u| *u != p.calendar_uid && p.calendar_by_uid(*u).is_some_and(|c| !c.is_base()))
        .collect();
    let bases: Vec<&WorkCalendar> = p.calendars.iter().filter(|c| !res_cals.contains(&c.uid)).collect();
    // calendars are known by name in MPX: give each base calendar a distinct one
    let mut names: HashMap<u32, String> = HashMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    for c in &bases {
        let stem = if c.name.trim().is_empty() { format!("Calendar {}", c.uid) } else { c.name.trim().to_string() };
        let mut name = stem.clone();
        let mut k = 2;
        while !taken.insert(name.to_lowercase()) {
            name = format!("{stem} ({k})");
            k += 1;
        }
        names.insert(c.uid, name);
    }
    let std = WorkCalendar::standard(0);
    for c in &bases {
        let (mut week, ex, _) = flatten(&p.calendars, c.uid, &|_| false);
        for (d, w) in week.iter_mut().enumerate() {
            if w.is_none() {
                *w = std.week[d].clone();
            }
        }
        write_calendar(&mut s, true, &names[&c.uid], &week, &ex);
    }
    let pname = names.get(&p.calendar_uid).cloned().unwrap_or_else(|| "Standard".into());

    let start = p.start_moment();
    let finish = p.finish_date();
    record(&mut s, 30, &[p.name.clone(), String::new(), p.manager.clone(), pname.clone(), date_text(start), date_text(finish), "0".into()]);

    // resources
    let res_fields: Vec<u32> = RES_FIELDS.iter().map(|f| f.0).collect();
    record(&mut s, 40, &RES_FIELDS.iter().map(|f| f.1.to_string()).collect::<Vec<_>>());
    record(&mut s, 41, &res_fields.iter().map(|f| f.to_string()).collect::<Vec<_>>());
    let res_ids: HashMap<u32, usize> = p.resources.iter().enumerate().map(|(i, r)| (r.uid, i + 1)).collect();
    for (i, r) in p.resources.iter().enumerate() {
        let f: Vec<String> = res_fields
            .iter()
            .map(|id| match id {
                1 => r.name.clone(),
                2 => r.initials.clone(),
                3 => r.group.clone(),
                40 => (i + 1).to_string(),
                41 => fmt_num(r.max_units),
                42 => format!("{}/h", money(r.rate)),
                44 => money(r.cost_per_use),
                49 => r.uid.to_string(),
                _ => String::new(),
            })
            .collect();
        record(&mut s, 50, &f);
        if let Some(cu) = r.calendar.filter(|u| p.calendar_by_uid(*u).is_some()) {
            if res_cals.contains(&cu) {
                let (week, ex, anchor) = flatten(&p.calendars, cu, &|u| names.contains_key(&u));
                let base = anchor.and_then(|a| names.get(&a)).unwrap_or(&pname);
                write_calendar(&mut s, false, base, &week, &ex);
            } else {
                write_calendar(&mut s, false, &names[&cu], &Default::default(), &[]);
            }
        }
    }

    // tasks: the project summary task (ID 0) first, as Microsoft Project writes it
    let wbs = p.wbs_numbers();
    let rollup = p.rollup_cost_work();
    let row_of: HashMap<u32, usize> = p.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
    let mut custom: Vec<(u32, usize)> = vec![];
    for (k, f) in p.custom_fields.iter().enumerate() {
        let field = if f.field_id >> 16 == 0x0B40 { task_field_name((f.field_id & 0xFFFF) as u16).unwrap_or_else(|| f.field.clone()) } else { f.field.clone() };
        let id = TASK_FIELDS.iter().find(|(n, name)| ((4..=13).contains(n) || (140..=144).contains(n)) && name.eq_ignore_ascii_case(field.trim()));
        if let Some(&(n, _)) = id.filter(|(n, _)| !custom.iter().any(|c| c.0 == *n)) {
            custom.push((n, k));
        }
    }
    let total_work: f64 = p.tasks.iter().zip(&rollup).filter(|(t, _)| t.level <= 1).map(|(_, r)| r.1).sum();
    let total_cost: f64 = p.tasks.iter().zip(&rollup).filter(|(t, _)| t.level <= 1).map(|(_, r)| r.0).sum();
    let mut rows: Vec<BTreeMap<u32, String>> = vec![];
    let mut task0 = BTreeMap::new();
    for (k, v) in [
        (1, p.name.clone()),
        (2, "0".into()),
        (3, "0".into()),
        (20, work_text((total_work * 60.0).round() as i64)),
        (30, money(total_cost)),
        (40, dur_text(pcal.work_between(start, finish).max(0), p.minutes_per_day)),
        (50, date_text(start)),
        (51, date_text(finish)),
        (80, yes_no(false)),
        (81, yes_no(false)),
        (90, "0".into()),
        (91, ConstraintType::Asap.label().into()),
        (95, "Medium".into()),
        (98, "0".into()),
        (99, "0".into()),
        (120, yes_no(true)),
    ] {
        task0.insert(k, v);
    }
    rows.push(task0);
    for (i, t) in p.tasks.iter().enumerate() {
        let mut r: BTreeMap<u32, String> = BTreeMap::new();
        let tcal = p.task_calendar(t);
        r.insert(1, t.name.clone());
        r.insert(2, wbs[i].clone());
        r.insert(3, t.level.to_string());
        r.insert(20, work_text((rollup[i].1 * 60.0).round() as i64));
        r.insert(30, money(rollup[i].0));
        r.insert(40, dur_text(t.duration, p.minutes_per_day));
        r.insert(44, format!("{}%", t.percent.min(100)));
        r.insert(50, date_text(t.start));
        r.insert(51, date_text(t.finish));
        if !t.summary {
            // progress as actual and remaining time, which is what Microsoft Project schedules from
            let actual = t.actual_duration();
            r.insert(42, dur_text(actual, p.minutes_per_day));
            r.insert(43, dur_text(t.duration - actual, p.minutes_per_day));
            if let Some(a) = t.actual_start.or((t.percent > 0).then_some(t.start)) {
                r.insert(58, date_text(a));
                if let Some(f) = t.actual_finish.or((t.percent >= 100).then_some(t.finish)) {
                    r.insert(59, date_text(f));
                }
            }
        }
        if let Some((bs, bf)) = t.baseline {
            r.insert(41, dur_text(tcal.work_between(bs, bf).max(0), p.minutes_per_day));
            r.insert(56, date_text(bs));
            r.insert(57, date_text(bf));
        }
        let kind = t.constraint_kind();
        if let (true, Some(c)) = (kind.needs_date(), t.constraint) {
            r.insert(68, date_text(c));
        }
        let preds: Vec<String> = t
            .preds
            .iter()
            .filter_map(|l| {
                let id = row_of.get(&l.pred)? + 1;
                let mut x = id.to_string();
                if l.kind != LinkType::FS || l.lag != 0 {
                    x.push_str(l.kind.label());
                }
                if l.lag > 0 {
                    x.push('+');
                }
                if l.lag != 0 {
                    x.push_str(&dur_text(l.lag, p.minutes_per_day));
                }
                Some(x)
            })
            .collect();
        r.insert(70, preds.join(","));
        r.insert(80, yes_no(t.task_type == TaskType::FixedDuration));
        r.insert(81, yes_no(t.is_milestone()));
        r.insert(82, yes_no(t.critical));
        r.insert(90, (i + 1).to_string());
        r.insert(91, kind.label().into());
        r.insert(95, PRIORITIES[(t.priority.clamp(100, 1000) / 100 - 1) as usize].into());
        r.insert(98, t.uid.to_string());
        r.insert(99, wbs[i].clone());
        r.insert(120, yes_no(t.summary));
        for &(n, k) in &custom {
            let v = p.custom_value(i, k).trim();
            let v = if n >= 140 { v.parse::<f64>().map(|x| format!("{x:.2}")).unwrap_or_default() } else { v.to_string() };
            r.insert(n, v);
        }
        rows.push(r);
    }
    // the field list holds the fields some task has a value for, in number order
    let fields: Vec<u32> = TASK_FIELDS.iter().map(|f| f.0).filter(|f| rows.iter().any(|r| r.get(f).is_some_and(|v| !v.is_empty()))).collect();
    record(&mut s, 60, &fields.iter().map(|f| TASK_FIELDS.iter().find(|x| x.0 == *f).map(|x| x.1).unwrap_or("").to_string()).collect::<Vec<_>>());
    record(&mut s, 61, &fields.iter().map(|f| f.to_string()).collect::<Vec<_>>());
    for (k, r) in rows.iter().enumerate() {
        record(&mut s, 70, &fields.iter().map(|f| r.get(f).cloned().unwrap_or_default()).collect::<Vec<_>>());
        let Some(t) = k.checked_sub(1).map(|i| &p.tasks[i]) else { continue };
        if !t.notes.is_empty() {
            record(&mut s, 71, &[t.notes.clone()]);
        }
        let pct = t.percent.min(100) as i64;
        for a in &t.assignments {
            let Some(res) = p.res_by_uid(a.res) else { continue };
            // only people (work resources) carry hours of work
            let work = if res.kind == ResKind::Work { a.work } else { 0 };
            let cost = match res.kind {
                ResKind::Work => res.rate * a.work as f64 / 60.0,
                ResKind::Material => res.rate * a.units,
                ResKind::Cost => res.rate,
            } + res.cost_per_use;
            let f = vec![
                res_ids[&a.res].to_string(),
                fmt_num(a.units),
                work_text(work),
                String::new(),
                work_text(work * pct / 100),
                String::new(),
                money(cost),
                String::new(),
                String::new(),
                date_text(t.start),
                date_text(t.finish),
                String::new(),
                a.res.to_string(),
            ];
            record(&mut s, 75, &f);
            s.push_str("76,,0,0,NA,NA\r\n");
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn ex(from: NaiveDate, to: NaiveDate, periods: Periods) -> CalException {
        CalException { name: "Exception".into(), from, to, periods }
    }

    #[test]
    fn sample_round_trip() {
        let mut p = Project::sample(d(2026, 12, 4));
        p.calendars[0].exceptions.push(ex(d(2026, 12, 19), d(2026, 12, 19), vec![(540, 780)]));
        p.calendars[0].exceptions.push(ex(d(2026, 12, 24), d(2026, 12, 25), vec![]));
        // resource calendars: a part-time Friday and days off, and one taken as it is
        let c = p.ensure_resource_calendar(2).unwrap();
        let cal = p.calendars.iter_mut().find(|x| x.uid == c).unwrap();
        cal.week[5] = Some(vec![(480, 720)]);
        cal.week[6] = Some(vec![(480, 600), (660, 720), (780, 1440)]);
        cal.exceptions.push(ex(d(2026, 11, 30), d(2026, 12, 1), vec![]));
        p.ensure_resource_calendar(4).unwrap();
        p.resources[2].initials = "J,L".into();
        p.resources[3].max_units = 0.5;
        p.resources[3].cost_per_use = 12.5;
        p.tasks[5].notes = "Line one, with \"quotes\"\nline two".into();
        p.tasks[8].constraint_type = ConstraintType::Snet;
        p.tasks[8].constraint = Some(p.tasks[8].start + Duration::days(1));
        p.tasks[8].priority = 700;
        p.tasks[8].task_type = TaskType::FixedDuration;
        p.tasks[18].preds[0] = Link { pred: p.tasks[14].uid, kind: LinkType::FF, lag: -DAY_MIN / 2 };
        p.tasks[16].assignments[0].units = 0.5;
        p.tasks[16].assignments[0].work = 3 * 240;
        p.custom_fields.push(CustomField { name: "Owner".into(), field: "Text2".into(), field_id: 0x0B40_0000 + 54, numeric: false });
        p.custom_fields.push(CustomField { name: "Score".into(), field: "Number1".into(), field_id: 0x0B40_0000 + 87, numeric: true });
        p.set_custom_value(2, 0, "Ops, Facilities".into());
        p.set_custom_value(3, 1, "4.5".into());
        // Text1 too: the first free text column, where a new feature is most likely to look
        p.custom_fields.push(CustomField { name: "Site".into(), field: "Text1".into(), field_id: 0x0B40_0000 + 51, numeric: false });
        p.set_custom_value(4, 2, "Leeds".into());
        p.schedule();

        let text = write_mpx(&p);
        assert!(text.starts_with("MPX,Microsoft Project for Windows,4.0,ANSI\r\n10,$,1,2,\",\",.\r\n"));
        assert!(text.contains("\r\n26,24/12/2026,25/12/2026,0\r\n"));
        assert!(text.contains("\r\n70,Office Relocation,0,0,"));
        assert!(!text.contains("$-0.00"), "MPXJ cannot read a negative zero amount");
        let back = read_mpx(&text, "x").unwrap();
        assert_eq!(back.source, "MPX");
        assert_eq!((back.name.as_str(), back.manager.as_str(), back.currency.as_str()), ("Office Relocation", "Project Manager", "$"));
        assert_eq!((back.start, back.calendar_uid, back.minutes_per_day, back.minutes_per_week), (p.start, p.calendar_uid, p.minutes_per_day, p.minutes_per_week));
        assert_eq!(back.calendars, p.calendars);
        assert_eq!(back.tasks.len(), p.tasks.len());
        for (a, b) in p.tasks.iter().zip(&back.tasks) {
            assert_eq!((a.uid, &a.name, a.level, a.duration, a.percent), (b.uid, &b.name, b.level, b.duration, b.percent), "{}", a.name);
            assert_eq!((a.start, a.finish), (b.start, b.finish), "{}", a.name);
            assert_eq!((a.actual_start, a.actual_finish, a.baseline), (b.actual_start, b.actual_finish, b.baseline), "{}", a.name);
            assert_eq!(a.preds, b.preds, "{}", a.name);
            assert_eq!((a.constraint_kind(), a.constraint, a.priority, a.task_type), (b.constraint_kind(), b.constraint, b.priority, b.task_type), "{}", a.name);
            assert_eq!((&a.notes, &a.assignments, a.is_milestone(), a.summary), (&b.notes, &b.assignments, b.is_milestone(), b.summary), "{}", a.name);
        }
        for (a, b) in p.resources.iter().zip(&back.resources) {
            assert_eq!((a.uid, &a.name, &a.initials, &a.group), (b.uid, &b.name, &b.initials, &b.group));
            assert_eq!((a.max_units, a.rate, a.cost_per_use, a.calendar), (b.max_units, b.rate, b.cost_per_use, b.calendar), "{}", a.name);
        }
        assert_eq!(back.resources.len(), p.resources.len());
        let col = |f: &str| back.custom_fields.iter().position(|c| c.field == f).unwrap();
        assert_eq!(back.custom_fields.len(), 3);
        // MPX has no column names: a reader that guesses one (say, that some Text column is a
        // category) mislabels the same column in other people's files
        assert!(back.custom_fields.iter().all(|f| f.name == f.field), "{:?}", back.custom_fields);
        assert_eq!((back.custom_value(2, col("Text2")), back.custom_value(3, col("Number1"))), ("Ops, Facilities", "4.5"));
        assert_eq!(back.custom_value(4, col("Text1")), "Leeds");
        // what MPX has no field for
        assert_eq!(back.tasks[19].deadline, None);
        assert!(p.tasks[19].deadline.is_some());
        // and the bytes of a file
        assert_eq!(read_mpx_bytes(&write_mpx_bytes(&back).unwrap(), "x").unwrap().tasks[5].notes, p.tasks[5].notes);
    }

    #[test]
    fn repeated_links_and_dotted_currencies() {
        let mut p = Project::sample(d(2026, 12, 4));
        p.currency = "kr.".into();
        p.resources[0].rate = 50.0;
        p.schedule();
        let text = write_mpx(&p);
        assert!(text.contains("kr.50"), "{text}");
        assert_eq!(read_mpx(&text, "x").unwrap().resources[0].rate, 50.0);
        // "2,2SS+50%": the second link to the same task is ignored, its % lag too
        let lines: Vec<&str> = text.lines().collect();
        let defs: Vec<&str> = lines.iter().find(|l| l.starts_with("61,")).unwrap().split(',').collect();
        let col = defs.iter().position(|f| f.trim() == "70").unwrap();
        let mut done = false;
        let edited: Vec<String> = lines
            .iter()
            .map(|l| {
                let mut f: Vec<String> = l.split(',').map(String::from).collect();
                if !done && l.starts_with("70,") && !l.contains('"') && f.get(col).is_some_and(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit())) {
                    f[col] = format!("\"{0},{0}SS+50%\"", f[col]);
                    done = true;
                }
                f.join(",")
            })
            .collect();
        assert!(done);
        assert!(read_mpx(&edited.join("\r\n"), "x").is_ok());
    }

    /// The sample as MPX with field `field` (61 number) of the task records `pick` chooses
    /// set by `set` (given the old value).
    fn edit_tasks(pick: impl Fn(usize) -> bool, field: &str, set: impl Fn(&str) -> String) -> (Project, String) {
        let mut p = Project::sample(d(2026, 12, 4));
        p.schedule();
        let text = write_mpx(&p);
        let lines: Vec<&str> = text.lines().collect();
        let defs: Vec<&str> = lines.iter().find(|l| l.starts_with("61,")).unwrap().split(',').collect();
        let col = defs.iter().position(|f| f.trim() == field).unwrap();
        let mut row = 0;
        let edited: Vec<String> = lines
            .iter()
            .map(|l| {
                if !l.starts_with("70,") || l.contains('"') {
                    return l.to_string();
                }
                row += 1;
                let mut f: Vec<String> = l.split(',').map(String::from).collect();
                // row 1 is the project summary task
                if row > 1 && pick(row - 2) {
                    while f.len() <= col {
                        f.push(String::new());
                    }
                    f[col] = set(&f[col]);
                }
                f.join(",")
            })
            .collect();
        (p, edited.join("\r\n"))
    }

    #[test]
    fn huge_lags_are_kept_in_range() {
        let pct = format!("FF+{}%", "9".repeat(30));
        for lag in ["FS+99999999999999999999999d", "SS-99999999999999999999999ed", &pct] {
            let (_, text) = edit_tasks(|i| i == 2, "70", |v| format!("{v}{lag}"));
            let back = read_mpx(&text, "x").unwrap();
            assert!(back.tasks.iter().flat_map(|t| &t.preds).all(|l| l.lag.abs() <= crate::xmlio::MAX_SPAN), "{lag}");
        }
        let (_, text) = edit_tasks(|i| i == 2, "40", |_| format!("{}d", "9".repeat(400)));
        assert!(read_mpx(&text, "x").unwrap().tasks.iter().all(|t| t.duration.abs() <= crate::xmlio::MAX_SPAN));
    }

    #[test]
    fn a_link_type_is_read_in_ascii_only() {
        // "ß" upper-cases to "SS" in Unicode, which must not make an SS link
        let (p, text) = edit_tasks(|i| i == 2, "70", |v| format!("{v}ß"));
        let back = read_mpx(&text, "x").unwrap();
        assert_eq!(back.tasks[2].preds.len(), p.tasks[2].preds.len());
        assert!(back.tasks[2].preds.iter().all(|l| l.kind == LinkType::FS));
    }

    #[test]
    fn times_out_of_range_are_rejected() {
        let fmt = Fmt { order: 1, date_sep: '/', time_sep: ':', am: "am".into(), pm: "pm".into(), dec: '.', base_year: 1950, year: 2026, mpd: DAY_MIN, mpw: WEEK_MIN };
        assert_eq!(fmt.time("1093:00"), None);
        assert_eq!(fmt.time("08:60"), None);
        assert_eq!(fmt.time("24:00"), Some(1440));
        assert_eq!(fmt.time("05:30 pm"), Some(1050));
    }

    #[test]
    fn out_of_range_uids_get_new_ones() {
        let (p, text) = edit_tasks(|i| i < 2, "98", |v| if v == "1" { "4294967296".into() } else { "4294967295".into() });
        let back = read_mpx(&text, "x").unwrap();
        assert_eq!(back.tasks.len(), p.tasks.len());
        let uids: HashSet<u32> = back.tasks.iter().map(|t| t.uid).collect();
        assert_eq!(uids.len(), back.tasks.len());
        assert!(!uids.contains(&0) && uids.iter().all(|u| *u < back.next_uid));
    }

    #[test]
    fn text_is_written_in_a_code_page_that_holds_it() {
        let mut p = Project::sample(d(2026, 12, 4));
        p.tasks[1].name = "Переезд офиса".into();
        p.schedule();
        let bytes = write_mpx_bytes(&p).unwrap();
        assert!(bytes.starts_with(b"MPX,Microsoft Project for Windows,4.0,RU\r\n"));
        assert_eq!(read_mpx_bytes(&bytes, "x").unwrap().tasks[1].name, p.tasks[1].name);
        // the sample itself stays ANSI
        assert!(write_mpx_bytes(&Project::sample(d(2026, 12, 4))).unwrap().starts_with(b"MPX,Microsoft Project for Windows,4.0,ANSI\r\n"));
        // nothing is lost silently
        p.tasks[2].name = "Ωμέγα".into();
        let e = write_mpx_bytes(&p).unwrap_err();
        assert!(e.contains('Ω') || e.contains('П'), "{e}");
    }

    #[test]
    fn blank_lines_and_byte_order_marks_before_the_header() {
        let p = Project::sample(d(2026, 12, 4));
        let text = write_mpx(&p);
        let n = p.tasks.len();
        assert_eq!(read_mpx_bytes(format!("\r\n  {text}").as_bytes(), "x").unwrap().tasks.len(), n);
        assert_eq!(read_mpx_bytes(format!("\u{feff}\n{text}").as_bytes(), "x").unwrap().tasks.len(), n);
        let mut le = vec![0xFF, 0xFE];
        le.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
        assert_eq!(read_mpx_bytes(&le, "x").unwrap().tasks.len(), n);
        // a code page named on a header after a blank line is still found
        let mut ru = b"\r\n".to_vec();
        ru.extend(write_mpx_bytes(&Project { name: "Проект".into(), ..p.clone() }).unwrap());
        assert_eq!(read_mpx_bytes(&ru, "x").unwrap().name, "Проект");
    }
}
