//! Project XML (MSPDI) import/export, with a tiny XML tree parser.

use crate::model::*;
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

#[derive(Debug, Default, Clone)]
pub struct Node {
    pub name: String,
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    pub fn child(&self, n: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == n)
    }
    pub fn all<'a>(&'a self, n: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == n)
    }
    pub fn txt(&self, n: &str) -> String {
        self.child(n).map(|c| c.text.trim().to_string()).unwrap_or_default()
    }
    pub fn int(&self, n: &str) -> Option<i64> {
        let t = self.txt(n);
        t.parse::<i64>().ok().or_else(|| t.parse::<f64>().ok().map(|f| f as i64))
    }
    pub fn num(&self, n: &str) -> Option<f64> {
        self.txt(n).parse().ok()
    }
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(j) = rest.find(';') {
            let ent = &rest[1..j];
            let rep = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = rep {
                out.push(c);
                rest = &rest[j + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

/// Text for an XML element. Characters XML can't hold (most control characters) are dropped,
/// as one of them makes the whole file unreadable for Microsoft Project.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// "08:00:00" -> minutes from midnight ("24:00:00" and "00:00:00" as an end mean midnight).
fn parse_time(s: &str, end: bool) -> Option<u16> {
    let mut it = s.trim().split(':');
    let h: u16 = it.next()?.trim().parse().ok()?;
    let m: u16 = it.next().unwrap_or("0").trim().parse().ok()?;
    let v = h * 60 + m;
    Some(if end && v == 0 { 1440 } else { v.min(1440) })
}

fn working_times(n: &Node) -> Periods {
    let mut out: Periods = vec![];
    if let Some(wt) = n.child("WorkingTimes") {
        for w in wt.all("WorkingTime") {
            if let (Some(a), Some(b)) = (parse_time(&w.txt("FromTime"), false), parse_time(&w.txt("ToTime"), true)) {
                if b > a {
                    out.push((a, b));
                }
            }
        }
    }
    crate::calendar::normalize(&mut out);
    out
}

/// Exceptions as runs of consecutive days with the same working time.
fn exception_runs(name: &str, mut days: Vec<NaiveDate>, periods: &Periods, out: &mut Vec<CalException>) {
    days.sort();
    days.dedup();
    for d in days {
        match out.last_mut() {
            Some(e) if e.name == name && e.periods == *periods && e.to.succ_opt() == Some(d) => e.to = d,
            _ => out.push(CalException { name: name.to_string(), from: d, to: d, periods: periods.clone() }),
        }
    }
}

/// All calendars of the file: base calendars and the calendars derived from them.
fn read_calendars(p: &Node) -> Vec<WorkCalendar> {
    let Some(cals) = p.child("Calendars") else { return vec![] };
    let mut out = vec![];
    for c in cals.all("Calendar") {
        let Some(uid) = c.int("UID").filter(|u| *u >= 0) else { continue };
        let base = c.int("BaseCalendarUID").filter(|b| *b >= 0 && *b != uid).map(|b| b as u32);
        let is_base = c.int("IsBaseCalendar").map(|v| v == 1).unwrap_or(base.is_none());
        let mut cal = WorkCalendar {
            uid: uid as u32,
            name: c.txt("Name"),
            base: if is_base { None } else { base },
            week: Default::default(),
            exceptions: vec![],
        };
        let mut found: Vec<(String, Vec<NaiveDate>, Periods)> = vec![];
        if let Some(wd) = c.child("WeekDays") {
            for w in wd.all("WeekDay") {
                let day = w.int("DayType").unwrap_or(-1);
                let working = w.int("DayWorking") == Some(1);
                let periods = if working { working_times(w) } else { vec![] };
                if (1..=7).contains(&day) {
                    cal.week[(day - 1) as usize] = Some(if working && periods.is_empty() { crate::calendar::standard_day() } else { periods });
                } else if day == 0 {
                    // older files keep exceptions as WeekDay entries with DayType 0
                    found.push(("Exception".into(), exception_days(w), if working && periods.is_empty() { crate::calendar::standard_day() } else { periods }));
                }
            }
        }
        if let Some(ex) = c.child("Exceptions") {
            for e in ex.all("Exception") {
                let working = e.int("DayWorking") == Some(1);
                let periods = if working { working_times(e) } else { vec![] };
                let periods = if working && periods.is_empty() { crate::calendar::standard_day() } else { periods };
                let name = e.txt("Name");
                found.push((if name.is_empty() { "Exception".into() } else { name }, exception_days(e), periods));
            }
        }
        // other work weeks (Project 2007 and later): their days become exceptions for their dates
        if let Some(ww) = c.child("WorkWeeks") {
            for w in ww.all("WorkWeek") {
                let Some(tp) = w.child("TimePeriod") else { continue };
                let (Some(from), Some(to)) = (parse_dt(&tp.txt("FromDate")), parse_dt(&tp.txt("ToDate"))) else { continue };
                let mut days_of: [Option<Periods>; 7] = Default::default();
                if let Some(wd) = w.child("WeekDays") {
                    for d in wd.all("WeekDay") {
                        let day = d.int("DayType").unwrap_or(0);
                        if (1..=7).contains(&day) {
                            let working = d.int("DayWorking") == Some(1);
                            days_of[(day - 1) as usize] = Some(if working { working_times(d) } else { vec![] });
                        }
                    }
                }
                let name = w.txt("Name");
                let (from, to) = (from.date(), to.date().min(from.date() + chrono::Duration::days(366 * 20)));
                let mut d = from;
                while d <= to {
                    if let Some(p) = &days_of[d.weekday().num_days_from_sunday() as usize] {
                        found.push((name.clone(), vec![d], p.clone()));
                    }
                    d += chrono::Duration::days(1);
                }
            }
        }
        // a date listed twice keeps its first entry, as Microsoft Project does
        let mut seen = HashSet::new();
        for (name, days, periods) in found {
            let days: Vec<NaiveDate> = days.into_iter().filter(|d| seen.insert(*d)).collect();
            exception_runs(&name, days, &periods, &mut cal.exceptions);
        }
        cal.exceptions.sort_by_key(|e| e.from);
        out.push(cal);
    }
    // a base calendar leaves no day unset
    let std = WorkCalendar::standard(0);
    for c in out.iter_mut().filter(|c| c.base.is_none()) {
        for d in 0..7 {
            if c.week[d].is_none() {
                c.week[d] = std.week[d].clone();
            }
        }
    }
    out
}

/// The days a calendar exception covers between its first and last day: every day for a plain
/// exception, or the days its recurrence picks (Type 1 daily, 2/3 yearly, 4/5 monthly,
/// 6 weekly). The pattern is anchored on the first day, which is always an occurrence.
fn exception_days(e: &Node) -> Vec<NaiveDate> {
    let mut out = vec![];
    let kind = e.int("Type").unwrap_or(1);
    let every = e.int("Period").unwrap_or(1).max(1);
    let wd = |d: NaiveDate| d.weekday().num_days_from_sunday();
    for tp in e.all("TimePeriod") {
        let (Some(from), Some(to)) = (parse_dt(&tp.txt("FromDate")), parse_dt(&tp.txt("ToDate"))) else { continue };
        let (from, to) = (from.date(), to.date());
        if to < from {
            continue;
        }
        let span = (to - from).num_days().min(366 * 60);
        let months = |d: NaiveDate| (d.year() - from.year()) as i64 * 12 + d.month0() as i64 - from.month0() as i64;
        // n-th (from 1) same weekday of the month, and whether it is the last one
        let nth = |d: NaiveDate| (d.day0() / 7 + 1, (d + chrono::Duration::days(7)).month() != d.month());
        let last_pos = e.int("MonthPosition") == Some(4);
        let by_position = |d: NaiveDate| wd(d) == wd(from) && if last_pos { nth(d).1 } else { nth(d).0 == nth(from).0 };
        let mut mask = e.int("DaysOfWeek").unwrap_or(0) as u32;
        if mask & (1 << wd(from)) == 0 {
            mask = 1 << wd(from);
        }
        for k in 0..=span {
            let d = from + chrono::Duration::days(k);
            let hit = match kind {
                2 => d.month() == from.month() && d.day() == from.day(),
                3 => d.month() == from.month() && by_position(d),
                4 => d.day() == from.day() && months(d) % every == 0,
                5 => by_position(d) && months(d) % every == 0,
                6 => mask & (1 << wd(d)) != 0 && ((k + wd(from) as i64) / 7) % every == 0,
                1 | 7 => k % every == 0,
                _ => span <= 31,
            };
            if hit {
                out.push(d);
            }
        }
    }
    out
}

pub fn parse_xml(src: &str) -> Result<Node, String> {
    let mut stack: Vec<Node> = vec![Node { name: "#root".into(), ..Default::default() }];
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            if src[i..].starts_with("<?") {
                i = src[i..].find("?>").map(|j| i + j + 2).ok_or("Unterminated processing instruction")?;
            } else if src[i..].starts_with("<!--") {
                i = src[i..].find("-->").map(|j| i + j + 3).ok_or("Unterminated comment")?;
            } else if src[i..].starts_with("<![CDATA[") {
                let end = src[i..].find("]]>").map(|j| i + j).ok_or("Unterminated CDATA")?;
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&src[i + 9..end]);
                }
                i = end + 3;
            } else if src[i..].starts_with("<!") {
                i = src[i..].find('>').map(|j| i + j + 1).ok_or("Bad declaration")?;
            } else if src[i..].starts_with("</") {
                let end = src[i..].find('>').map(|j| i + j).ok_or("Bad end tag")?;
                let node = stack.pop().ok_or("Unbalanced XML")?;
                if stack.is_empty() {
                    return Err("Unbalanced XML".into());
                }
                stack.last_mut().unwrap().children.push(node);
                i = end + 1;
            } else {
                let end = src[i..].find('>').map(|j| i + j).ok_or("Bad tag")?;
                let inner = &src[i + 1..end];
                let self_close = inner.ends_with('/');
                let inner = inner.trim_end_matches('/');
                let name = inner.split_whitespace().next().unwrap_or("").to_string();
                let name = name.rsplit(':').next().unwrap_or("").to_string();
                let node = Node { name, ..Default::default() };
                if self_close {
                    stack.last_mut().unwrap().children.push(node);
                } else {
                    stack.push(node);
                }
                i = end + 1;
            }
        } else {
            let end = src[i..].find('<').map(|j| i + j).unwrap_or(b.len());
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&unescape(&src[i..end]));
            }
            i = end;
        }
    }
    while stack.len() > 1 {
        let n = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(n);
    }
    Ok(stack.pop().unwrap())
}

fn parse_dt(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .ok()
        .or_else(|| NaiveDateTime::parse_from_str(&s[..s.len().min(16)], "%Y-%m-%dT%H:%M").ok())
}

/// "PT8H0M0S" -> minutes
fn parse_iso_dur(s: &str) -> Option<i64> {
    let s = s.trim();
    let s = s.strip_prefix('-').unwrap_or(s);
    let rest = s.strip_prefix('P')?;
    let (date_part, time_part) = match rest.find('T') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    let mut total = 0.0f64;
    let mut num = String::new();
    for c in date_part.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let v: f64 = num.parse().unwrap_or(0.0);
            num.clear();
            total += match c {
                'Y' => v * 12.0 * 20.0 * DAY_MIN as f64,
                'M' => v * 20.0 * DAY_MIN as f64,
                'W' => v * WEEK_MIN as f64,
                'D' => v * DAY_MIN as f64,
                _ => 0.0,
            };
        }
    }
    for c in time_part.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let v: f64 = num.parse().unwrap_or(0.0);
            num.clear();
            total += match c {
                'H' => v * 60.0,
                'M' => v,
                'S' => v / 60.0,
                _ => 0.0,
            };
        }
    }
    Some(total.round() as i64)
}

fn iso_dur(min: i64) -> String {
    format!("PT{}H{}M0S", min / 60, min % 60)
}

fn xdt(d: NaiveDateTime) -> String {
    d.format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn read_mspdi(src: &str, fallback_name: &str) -> Result<Project, String> {
    let root = parse_xml(src)?;
    let p = root.child("Project").ok_or("This XML file is not a project file (no <Project> element).")?;
    let tasks_node = p.child("Tasks");
    let mut start: Option<NaiveDate> = parse_dt(&p.txt("StartDate")).map(|d| d.date());
    let mut raw = vec![];
    if let Some(tn) = tasks_node {
        for t in tn.all("Task") {
            if t.int("IsNull") == Some(1) {
                continue;
            }
            let uid = t.int("UID").unwrap_or(-1);
            if uid < 0 {
                continue;
            }
            raw.push(t);
        }
    }
    raw.sort_by_key(|t| t.int("ID").unwrap_or(0));
    // Tasks that already started can lie before the project start date; the plan has to
    // begin early enough to hold them.
    let first_task = raw.iter().filter(|t| t.int("UID") != Some(0)).filter_map(|t| parse_dt(&t.txt("Start"))).min().map(|d| d.date());
    start = match (start, first_task) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let start = start.unwrap_or_else(|| chrono::Local::now().date_naive());
    let mut proj = Project::new_blank(start);
    proj.start = start;
    let title = p.txt("Title");
    let name = p.txt("Name");
    proj.name = if !title.is_empty() {
        title
    } else if !name.is_empty() {
        name.trim_end_matches(".xml").to_string()
    } else {
        fallback_name.to_string()
    };
    proj.manager = p.txt("Manager");
    proj.source = "Project XML".into();
    let cur = p.txt("CurrencySymbol");
    if !cur.is_empty() {
        proj.currency = cur;
    }
    proj.status_date = parse_dt(&p.txt("StatusDate")).map(|d| d.date());
    let cals = read_calendars(p);
    if !cals.is_empty() {
        proj.calendars = cals;
        proj.calendar_uid = p
            .int("CalendarUID")
            .map(|u| u as u32)
            .filter(|u| proj.calendars.iter().any(|c| c.uid == *u && c.is_base()))
            .or_else(|| proj.calendars.iter().find(|c| c.is_base()).map(|c| c.uid))
            .unwrap_or(proj.calendars[0].uid);
        if !proj.calendars.iter().any(|c| c.is_base()) {
            let uid = proj.alloc_cal_uid();
            proj.calendars.push(WorkCalendar::standard(uid));
            proj.calendar_uid = uid;
        }
    }
    // Durations are kept in working minutes; these say how many make a day, week or month.
    proj.minutes_per_day = p.int("MinutesPerDay").filter(|m| (60..=1440).contains(m)).unwrap_or(DAY_MIN);
    proj.minutes_per_week = p.int("MinutesPerWeek").filter(|m| (60..=10080).contains(m)).unwrap_or(proj.minutes_per_day * 5);
    proj.days_per_month = p.int("DaysPerMonth").filter(|m| (1..=31).contains(m)).unwrap_or(20);
    let mpw = proj.minutes_per_week;
    let cal_uids: HashSet<u32> = proj.calendars.iter().map(|c| c.uid).collect();
    let cal_ref = |n: &Node| n.int("CalendarUID").filter(|u| *u >= 0 && cal_uids.contains(&(*u as u32))).map(|u| u as u32);
    // custom task fields (extended attributes) with their names
    let mut ext_ids: Vec<u32> = vec![];
    if let Some(ea) = p.child("ExtendedAttributes") {
        for a in ea.all("ExtendedAttribute") {
            let mut id = a.int("FieldID").unwrap_or(0).max(0) as u32;
            let mut field = a.txt("FieldName");
            if id == 0 {
                id = task_field_id(&field).map(|f| 0x0B40_0000 + f as u32).unwrap_or(0);
            }
            if id >> 16 != 0x0B40 || ext_ids.contains(&id) {
                continue;
            }
            if field.is_empty() {
                field = task_field_name((id & 0xFFFF) as u16).unwrap_or_default();
            }
            let alias = a.txt("Alias");
            let name = if alias.is_empty() { field.clone() } else { alias };
            if name.is_empty() {
                continue;
            }
            let numeric = ["Number", "Cost"].iter().any(|k| field.starts_with(k));
            ext_ids.push(id);
            proj.custom_fields.push(CustomField { name, field, field_id: id, numeric });
        }
    }
    let mut pct_lags: Vec<(usize, usize, f64)> = vec![];
    let mut file_starts: HashMap<u32, NaiveDateTime> = HashMap::new();
    for t in &raw {
        let uid = t.int("UID").unwrap_or(0) as u32;
        if uid == 0 {
            if proj.name.is_empty() {
                proj.name = t.txt("Name");
            }
            continue;
        }
        let dur = parse_iso_dur(&t.txt("Duration")).unwrap_or(0);
        let mut task = Task::new(uid, &t.txt("Name"), dur);
        task.level = t.int("OutlineLevel").unwrap_or(1).max(1) as u32;
        task.percent = t.int("PercentComplete").unwrap_or(0).clamp(0, 100) as u8;
        task.milestone = t.int("Milestone") == Some(1);
        task.notes = t.txt("Notes");
        task.task_type = TaskType::from_ms(t.int("Type").unwrap_or(0));
        task.effort_driven = t.int("EffortDriven") == Some(1);
        task.calendar = cal_ref(t);
        task.ignore_resource_calendar = t.int("IgnoreResourceCalendar") == Some(1);
        task.priority = t.int("Priority").filter(|p| (0..=1000).contains(p)).unwrap_or(500) as u32;
        task.constraint_type = ConstraintType::from_ms(t.int("ConstraintType").unwrap_or(0));
        task.constraint = if task.constraint_type.needs_date() { parse_dt(&t.txt("ConstraintDate")) } else { None };
        task.deadline = parse_dt(&t.txt("Deadline"));
        task.actual_start = parse_dt(&t.txt("ActualStart"));
        task.actual_finish = parse_dt(&t.txt("ActualFinish")).filter(|_| task.actual_start.is_some());
        let st = parse_dt(&t.txt("Start"));
        if t.int("Manual") == Some(1) {
            task.mode = TaskMode::Manual;
            task.manual_start = parse_dt(&t.txt("ManualStart")).or(st);
            if let Some(md) = parse_iso_dur(&t.txt("ManualDuration")) {
                task.duration = md;
            }
        } else if let Some(st) = st {
            file_starts.insert(uid, st);
        }
        for l in t.all("PredecessorLink") {
            let pu = l.int("PredecessorUID").unwrap_or(-1);
            if pu < 1 {
                continue;
            }
            // LinkLag is in tenths of a minute (tenths of a percent for % lags).
            let raw_lag = l.num("LinkLag").unwrap_or(0.0) / 10.0;
            let lag = match l.int("LagFormat").unwrap_or(7) {
                19 | 20 | 51 | 52 => {
                    pct_lags.push((proj.tasks.len(), task.preds.len(), raw_lag));
                    0
                }
                // elapsed time runs through nights and weekends: count only its working share
                4 | 6 | 8 | 10 | 12 | 36 | 38 | 40 | 42 | 44 => (raw_lag * mpw as f64 / (7.0 * 1440.0)).round() as i64,
                _ => raw_lag.round() as i64,
            };
            task.preds.push(Link { pred: pu as u32, kind: LinkType::from_ms(l.int("Type").unwrap_or(1)), lag });
        }
        if let (Some(bs), Some(bf)) = t
            .all("Baseline")
            .find(|b| b.int("Number") == Some(0))
            .map(|b| (parse_dt(&b.txt("Start")), parse_dt(&b.txt("Finish"))))
            .unwrap_or((None, None))
        {
            task.baseline = Some((bs, bf));
        }
        if !ext_ids.is_empty() {
            task.custom = vec![String::new(); ext_ids.len()];
            for a in t.all("ExtendedAttribute") {
                let id = a.int("FieldID").unwrap_or(0).max(0) as u32;
                if let Some(k) = ext_ids.iter().position(|&x| x == id) {
                    let v = a.txt("Value");
                    task.custom[k] = match (proj.custom_fields[k].numeric, v.parse::<f64>()) {
                        (true, Ok(n)) => fmt_custom_number(n),
                        _ => v,
                    };
                }
            }
        }
        proj.tasks.push(task);
    }
    // a % lag is a share of the predecessor's duration
    let durs: HashMap<u32, i64> = proj.tasks.iter().map(|t| (t.uid, t.duration)).collect();
    for (ti, li, pct) in pct_lags {
        let link = &mut proj.tasks[ti].preds[li];
        link.lag = (durs.get(&link.pred).copied().unwrap_or(0) as f64 * pct / 100.0).round() as i64;
    }
    proj.normalize_levels();
    let uids: HashSet<u32> = proj.tasks.iter().map(|t| t.uid).collect();
    for t in proj.tasks.iter_mut() {
        t.preds.retain(|l| uids.contains(&l.pred));
    }
    // remove loops defensively
    for k in 0..proj.tasks.len() {
        let links = std::mem::take(&mut proj.tasks[k].preds);
        for l in links {
            let su = proj.tasks[k].uid;
            if !proj.creates_cycle(l.pred, su) {
                proj.tasks[k].preds.push(l);
            }
        }
    }
    if let Some(rn) = p.child("Resources") {
        for r in rn.all("Resource") {
            let uid = r.int("UID").unwrap_or(0);
            let name = r.txt("Name");
            if uid < 1 || name.is_empty() || r.int("IsNull") == Some(1) {
                continue;
            }
            let mut res = Resource::new(uid as u32, &name);
            let ini = r.txt("Initials");
            if !ini.is_empty() {
                res.initials = ini;
            }
            res.group = r.txt("Group");
            res.kind = match r.int("Type") {
                Some(0) => ResKind::Material,
                Some(2) => ResKind::Cost,
                _ => ResKind::Work,
            };
            res.max_units = r.num("MaxUnits").unwrap_or(1.0);
            res.rate = r.num("StandardRate").unwrap_or(0.0);
            res.cost_per_use = r.num("CostPerUse").unwrap_or(0.0);
            res.calendar = cal_ref(r).filter(|_| res.kind == ResKind::Work);
            proj.resources.push(res);
        }
    }
    let kinds: HashMap<u32, ResKind> = proj.resources.iter().map(|r| (r.uid, r.kind)).collect();
    if let Some(an) = p.child("Assignments") {
        let idx: HashMap<u32, usize> = proj.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
        for a in an.all("Assignment") {
            let tu = a.int("TaskUID").unwrap_or(-1);
            let ru = a.int("ResourceUID").unwrap_or(-1);
            let Some(&kind) = kinds.get(&(ru.max(0) as u32)) else { continue };
            if tu < 1 || ru < 1 {
                continue;
            }
            if let Some(&i) = idx.get(&(tu as u32)) {
                let t = &mut proj.tasks[i];
                if t.has_resource(ru as u32) {
                    continue;
                }
                let units = a.num("Units").unwrap_or(1.0).max(0.0);
                let work = if kind == ResKind::Work {
                    parse_iso_dur(&a.txt("Work")).unwrap_or((t.duration as f64 * units).round() as i64)
                } else {
                    0
                };
                t.assignments.push(Assignment::new(ru as u32, units, work));
            }
        }
    }
    proj.next_uid = proj.tasks.iter().map(|t| t.uid).max().unwrap_or(0) + 1;
    proj.next_res_uid = proj.resources.iter().map(|r| r.uid).max().unwrap_or(0) + 1;
    proj.schedule();
    for t in proj.tasks.iter_mut() {
        if t.summary {
            t.milestone = false;
        }
    }
    proj.keep_file_starts(&file_starts);
    Ok(proj)
}

fn write_periods(s: &mut String, p: &Periods) {
    if p.is_empty() {
        return;
    }
    let t = |m: u16| if m >= 1440 { "00:00:00".to_string() } else { format!("{:02}:{:02}:00", m / 60, m % 60) };
    let _ = write!(s, "<WorkingTimes>");
    for &(a, b) in p {
        let _ = write!(s, "<WorkingTime><FromTime>{}</FromTime><ToTime>{}</ToTime></WorkingTime>", t(a), t(b));
    }
    let _ = write!(s, "</WorkingTimes>");
}

fn write_calendar(s: &mut String, c: &WorkCalendar) {
    let _ = write!(
        s,
        "<Calendar><UID>{}</UID><Name>{}</Name><IsBaseCalendar>{}</IsBaseCalendar><IsBaselineCalendar>0</IsBaselineCalendar><BaseCalendarUID>{}</BaseCalendarUID>",
        c.uid,
        escape(&c.name),
        if c.is_base() { 1 } else { 0 },
        c.base.map(|b| b as i64).unwrap_or(-1)
    );
    if c.week.iter().any(|w| w.is_some()) {
        let _ = write!(s, "<WeekDays>");
        for (d, w) in c.week.iter().enumerate() {
            if let Some(p) = w {
                let _ = write!(s, "<WeekDay><DayType>{}</DayType><DayWorking>{}</DayWorking>", d + 1, if p.is_empty() { 0 } else { 1 });
                write_periods(s, p);
                let _ = write!(s, "</WeekDay>");
            }
        }
        let _ = write!(s, "</WeekDays>");
    }
    if !c.exceptions.is_empty() {
        let _ = write!(s, "<Exceptions>");
        for e in &c.exceptions {
            let _ = write!(
                s,
                "<Exception><EnteredByOccurrences>0</EnteredByOccurrences><TimePeriod><FromDate>{}T00:00:00</FromDate><ToDate>{}T23:59:00</ToDate></TimePeriod><Occurrences>{}</Occurrences><Name>{}</Name><Type>1</Type><DayWorking>{}</DayWorking>",
                e.from.format("%Y-%m-%d"),
                e.to.format("%Y-%m-%d"),
                (e.to - e.from).num_days() + 1,
                escape(if e.name.is_empty() { "Exception" } else { &e.name }),
                if e.working() { 1 } else { 0 }
            );
            write_periods(s, &e.periods);
            let _ = write!(s, "</Exception>");
        }
        let _ = write!(s, "</Exceptions>");
    }
    let _ = writeln!(s, "</Calendar>");
}

/// Project XML (MSPDI) as Microsoft Project writes it. Elements follow the order of the
/// MSPDI schema, which Microsoft Project expects.
pub fn write_mspdi(p: &Project) -> String {
    let mut s = String::new();
    let _ = writeln!(s, r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    let _ = writeln!(s, r#"<Project xmlns="http://schemas.microsoft.com/project">"#);
    let _ = writeln!(s, "<SaveVersion>14</SaveVersion>");
    let _ = writeln!(s, "<Name>{}.xml</Name>", escape(&p.name));
    let _ = writeln!(s, "<Title>{}</Title>", escape(&p.name));
    if !p.manager.is_empty() {
        let _ = writeln!(s, "<Manager>{}</Manager>", escape(&p.manager));
    }
    let pcal = p.calendar();
    let _ = writeln!(s, "<ScheduleFromStart>1</ScheduleFromStart>");
    let _ = writeln!(s, "<StartDate>{}</StartDate>", xdt(p.start_moment()));
    let _ = writeln!(s, "<FinishDate>{}</FinishDate>", xdt(p.finish_date()));
    let _ = writeln!(s, "<CurrencySymbol>{}</CurrencySymbol>", escape(&p.currency));
    let _ = writeln!(s, "<CalendarUID>{}</CalendarUID>", p.calendar_uid);
    let day_start = pcal.day_start(p.start).format("%H:%M:%S");
    let day_end = pcal.day_end(p.start).format("%H:%M:%S");
    let _ = writeln!(s, "<DefaultStartTime>{day_start}</DefaultStartTime>");
    let _ = writeln!(s, "<DefaultFinishTime>{day_end}</DefaultFinishTime>");
    let _ = writeln!(s, "<MinutesPerDay>{}</MinutesPerDay>", p.minutes_per_day);
    let _ = writeln!(s, "<MinutesPerWeek>{}</MinutesPerWeek>", p.minutes_per_week);
    let _ = writeln!(s, "<DaysPerMonth>{}</DaysPerMonth>", p.days_per_month);
    let _ = writeln!(s, "<DurationFormat>7</DurationFormat>");
    if let Some(sd) = p.status_date {
        let _ = writeln!(s, "<StatusDate>{}</StatusDate>", xdt(pcal.day_end(sd)));
    }
    let _ = writeln!(s, "<NewTasksAreManual>0</NewTasksAreManual>");
    let ext: Vec<(usize, &CustomField)> = p.custom_fields.iter().enumerate().filter(|(_, f)| f.field_id >> 16 == 0x0B40).collect();
    if !ext.is_empty() {
        let _ = writeln!(s, "<ExtendedAttributes>");
        for (_, f) in &ext {
            let field = task_field_name((f.field_id & 0xFFFF) as u16).unwrap_or_else(|| f.field.clone());
            let _ = writeln!(
                s,
                "<ExtendedAttribute><FieldID>{}</FieldID><FieldName>{}</FieldName><Alias>{}</Alias></ExtendedAttribute>",
                f.field_id,
                escape(&field),
                escape(&f.name)
            );
        }
        let _ = writeln!(s, "</ExtendedAttributes>");
    }
    // calendars: base calendars first, as derived ones refer to them
    let _ = writeln!(s, "<Calendars>");
    for c in p.calendars.iter().filter(|c| c.is_base()).chain(p.calendars.iter().filter(|c| !c.is_base())) {
        write_calendar(&mut s, c);
    }
    let _ = writeln!(s, "</Calendars>");

    let wbs = p.wbs_numbers();
    let rollup = p.rollup_cost_work();
    let _ = writeln!(s, "<Tasks>");
    // project summary task
    let _ = writeln!(
        s,
        "<Task><UID>0</UID><ID>0</ID><Name>{}</Name><Type>1</Type><IsNull>0</IsNull><OutlineNumber>0</OutlineNumber><OutlineLevel>0</OutlineLevel><Start>{}</Start><Finish>{}</Finish><Summary>1</Summary></Task>",
        escape(&p.name),
        xdt(p.start_moment()),
        xdt(p.finish_date())
    );
    for (i, t) in p.tasks.iter().enumerate() {
        let manual = t.mode == TaskMode::Manual;
        let tcal = p.task_calendar(t);
        let _ = write!(s, "<Task><UID>{}</UID><ID>{}</ID><Name>{}</Name>", t.uid, i + 1, escape(&t.name));
        let _ = write!(s, "<Type>{}</Type><IsNull>0</IsNull>", if t.summary { 1 } else { t.task_type.to_ms() });
        let _ = write!(s, "<WBS>{}</WBS><OutlineNumber>{}</OutlineNumber><OutlineLevel>{}</OutlineLevel>", wbs[i], wbs[i], t.level);
        let _ = write!(s, "<Priority>{}</Priority><Start>{}</Start><Finish>{}</Finish>", t.priority, xdt(t.start), xdt(t.finish));
        let _ = write!(s, "<Duration>{}</Duration>", iso_dur(t.duration));
        if manual {
            let _ = write!(s, "<ManualStart>{}</ManualStart><ManualFinish>{}</ManualFinish><ManualDuration>{}</ManualDuration>", xdt(t.start), xdt(t.finish), iso_dur(t.duration));
        }
        let _ = write!(s, "<DurationFormat>7</DurationFormat>");
        let _ = write!(s, "<Work>{}</Work>", iso_dur((rollup[i].1 * 60.0).round() as i64));
        let _ = write!(s, "<EffortDriven>{}</EffortDriven>", if t.effort_driven { 1 } else { 0 });
        let _ = write!(s, "<Estimated>0</Estimated>");
        let _ = write!(s, "<Milestone>{}</Milestone><Summary>{}</Summary>", if t.is_milestone() { 1 } else { 0 }, if t.summary { 1 } else { 0 });
        let _ = write!(s, "<Critical>{}</Critical>", if t.critical { 1 } else { 0 });
        let _ = write!(s, "<LateStart>{}</LateStart><LateFinish>{}</LateFinish>", xdt(t.late_start), xdt(t.late_finish));
        let _ = write!(s, "<TotalSlack>{}</TotalSlack>", t.slack * 10);
        let _ = write!(s, "<PercentComplete>{}</PercentComplete>", t.percent);
        let _ = write!(s, "<Cost>{:.2}</Cost>", rollup[i].0);
        if !t.summary {
            // progress as actual and remaining time, which is what Microsoft Project schedules from
            let actual = t.actual_duration();
            let a_start = t.actual_start.or((t.percent > 0).then_some(t.start));
            let a_finish = t.actual_finish.or((t.percent >= 100).then_some(t.finish));
            if let Some(a) = a_start {
                let _ = write!(s, "<ActualStart>{}</ActualStart>", xdt(a));
            }
            if let Some(f) = a_finish {
                let _ = write!(s, "<ActualFinish>{}</ActualFinish>", xdt(f));
            }
            let _ = write!(s, "<ActualDuration>{}</ActualDuration><RemainingDuration>{}</RemainingDuration>", iso_dur(actual), iso_dur(t.duration - actual));
        }
        let kind = t.constraint_kind();
        let _ = write!(s, "<ConstraintType>{}</ConstraintType>", kind.to_ms());
        let _ = write!(s, "<CalendarUID>{}</CalendarUID>", t.calendar.map(|c| c as i64).unwrap_or(-1));
        if let (true, Some(c)) = (kind.needs_date(), t.constraint) {
            let _ = write!(s, "<ConstraintDate>{}</ConstraintDate>", xdt(c));
        }
        if let Some(d) = t.deadline {
            let _ = write!(s, "<Deadline>{}</Deadline>", xdt(d));
        }
        let _ = write!(s, "<IgnoreResourceCalendar>{}</IgnoreResourceCalendar>", if t.ignore_resource_calendar { 1 } else { 0 });
        if !t.notes.is_empty() {
            let _ = write!(s, "<Notes>{}</Notes>", escape(&t.notes));
        }
        for l in &t.preds {
            let _ = write!(
                s,
                "<PredecessorLink><PredecessorUID>{}</PredecessorUID><Type>{}</Type><CrossProject>0</CrossProject><LinkLag>{}</LinkLag><LagFormat>7</LagFormat></PredecessorLink>",
                l.pred,
                l.kind.to_ms(),
                l.lag * 10
            );
        }
        for (k, f) in &ext {
            let v = p.custom_value(i, *k);
            if !v.is_empty() {
                let _ = write!(s, "<ExtendedAttribute><FieldID>{}</FieldID><Value>{}</Value></ExtendedAttribute>", f.field_id, escape(v));
            }
        }
        if let Some((bs, bf)) = t.baseline {
            let bd = tcal.work_between(bs, bf).max(0);
            let _ = write!(
                s,
                "<Baseline><Number>0</Number><Start>{}</Start><Finish>{}</Finish><Duration>{}</Duration><DurationFormat>7</DurationFormat><EstimatedDuration>0</EstimatedDuration></Baseline>",
                xdt(bs),
                xdt(bf),
                iso_dur(bd)
            );
        }
        let _ = write!(s, "<Active>1</Active><Manual>{}</Manual>", if manual { 1 } else { 0 });
        let _ = writeln!(s, "</Task>");
    }
    let _ = writeln!(s, "</Tasks>");
    let _ = writeln!(s, "<Resources>");
    let _ = writeln!(s, "<Resource><UID>0</UID><ID>0</ID><Type>1</Type><IsNull>0</IsNull></Resource>");
    for (i, r) in p.resources.iter().enumerate() {
        let _ = write!(
            s,
            "<Resource><UID>{}</UID><ID>{}</ID><Name>{}</Name><Type>{}</Type><IsNull>0</IsNull><Initials>{}</Initials><Group>{}</Group><MaxUnits>{:.2}</MaxUnits><StandardRate>{:.2}</StandardRate><StandardRateFormat>2</StandardRateFormat><CostPerUse>{:.2}</CostPerUse>",
            r.uid,
            i + 1,
            escape(&r.name),
            match r.kind {
                ResKind::Material => 0,
                ResKind::Work => 1,
                ResKind::Cost => 2,
            },
            escape(&r.initials),
            escape(&r.group),
            r.max_units,
            r.rate,
            r.cost_per_use
        );
        if let Some(c) = r.calendar.filter(|c| p.calendar_by_uid(*c).is_some()) {
            let _ = write!(s, "<CalendarUID>{c}</CalendarUID>");
        }
        let _ = writeln!(s, "</Resource>");
    }
    let _ = writeln!(s, "</Resources>");
    let _ = writeln!(s, "<Assignments>");
    let mut auid = 1;
    for t in &p.tasks {
        for a in &t.assignments {
            let pct = t.percent.min(100) as i64;
            let _ = write!(s, "<Assignment><UID>{}</UID><TaskUID>{}</TaskUID><ResourceUID>{}</ResourceUID><PercentWorkComplete>{}</PercentWorkComplete>", auid, t.uid, a.res, pct);
            if let Some(f) = t.actual_finish.or((pct >= 100).then_some(t.finish)) {
                let _ = write!(s, "<ActualFinish>{}</ActualFinish>", xdt(f));
            }
            if let Some(st) = t.actual_start.or((pct > 0).then_some(t.start)) {
                let _ = write!(s, "<ActualStart>{}</ActualStart>", xdt(st));
            }
            // only people (work resources) carry hours of work
            let work = if p.res_by_uid(a.res).map_or(true, |x| x.kind == ResKind::Work) { Some(a.work) } else { None };
            if let Some(w) = work {
                let _ = write!(s, "<ActualWork>{}</ActualWork>", iso_dur(w * pct / 100));
            }
            let _ = write!(s, "<Finish>{}</Finish>", xdt(t.finish));
            if let Some(w) = work {
                let _ = write!(s, "<RemainingWork>{}</RemainingWork>", iso_dur(w - w * pct / 100));
            }
            let _ = write!(s, "<Start>{}</Start><Units>{}</Units>", xdt(t.start), fmt_num(a.units));
            if let Some(w) = work {
                let _ = write!(s, "<Work>{}</Work>", iso_dur(w));
            }
            let _ = writeln!(s, "</Assignment>");
            auid += 1;
        }
    }
    let _ = writeln!(s, "</Assignments>");
    let _ = writeln!(s, "</Project>");
    s
}

/// Export the task list as CSV (opens in any spreadsheet).
pub fn write_csv(p: &Project) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut out = String::from("ID,WBS,Task Name,Duration,Start,Finish,Predecessors,Resource Names,% Complete,Cost");
    for f in &p.custom_fields {
        out.push(',');
        out.push_str(&q(&f.name));
    }
    out.push('\n');
    let wbs = p.wbs_numbers();
    let roll = p.rollup_cost_work();
    for (i, t) in p.tasks.iter().enumerate() {
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{}%,{:.2}",
            i + 1,
            q(&wbs[i]),
            q(&format!("{}{}", "  ".repeat(t.level as usize - 1), t.name)),
            q(&fmt_duration(t.duration)),
            t.start.format("%Y-%m-%d %H:%M"),
            t.finish.format("%Y-%m-%d %H:%M"),
            q(&p.pred_text(t)),
            q(&p.resource_names(t)),
            t.percent,
            roll[i].0
        );
        if !p.custom_fields.is_empty() {
            out.pop();
            for k in 0..p.custom_fields.len() {
                out.push(',');
                out.push_str(&q(p.custom_value(i, k)));
            }
            out.push('\n');
        }
    }
    let _ = out.len();
    let _ = p.start.year();
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn project(calendar: &str, extra: &str, tasks: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><Project xmlns="http://schemas.microsoft.com/project"><Title>T</Title>{extra}<CalendarUID>1</CalendarUID>
            <Calendars>{calendar}</Calendars><Tasks>{tasks}</Tasks></Project>"#
        )
    }

    const TASK: &str = "<Task><UID>1</UID><ID>1</ID><Name>A</Name><Start>2026-01-05T08:00:00</Start><Duration>PT40H0M0S</Duration><OutlineLevel>1</OutlineLevel></Task>";

    /// Weekdays the project calendar has off, between two dates.
    fn days_off(p: &Project, from: NaiveDate, to: NaiveDate) -> Vec<NaiveDate> {
        let cal = p.calendar();
        let mut out = vec![];
        let mut x = from;
        while x <= to {
            if !is_weekend(x) && !cal.is_work_day(x) {
                out.push(x);
            }
            x += chrono::Duration::days(1);
        }
        out
    }

    #[test]
    fn recurring_exceptions_pick_only_their_days() {
        let cal = r#"<Calendar><UID>1</UID><BaseCalendarUID>2</BaseCalendarUID><IsBaseCalendar>1</IsBaseCalendar><Exceptions>
            <Exception><TimePeriod><FromDate>2026-12-25T00:00:00</FromDate><ToDate>2028-12-25T23:59:00</ToDate></TimePeriod><Occurrences>3</Occurrences><Type>2</Type><Month>11</Month><MonthDay>25</MonthDay><DayWorking>0</DayWorking></Exception>
            <Exception><TimePeriod><FromDate>2026-01-06T00:00:00</FromDate><ToDate>2026-01-20T23:59:00</ToDate></TimePeriod><Type>6</Type><Period>1</Period><DaysOfWeek>4</DaysOfWeek><DayWorking>0</DayWorking></Exception>
            <Exception><TimePeriod><FromDate>2026-05-25T00:00:00</FromDate><ToDate>2027-05-31T23:59:00</ToDate></TimePeriod><Type>3</Type><MonthPosition>4</MonthPosition><MonthItem>4</MonthItem><Month>4</Month><DayWorking>0</DayWorking></Exception>
            <Exception><TimePeriod><FromDate>2026-03-02T00:00:00</FromDate><ToDate>2026-03-02T23:59:00</ToDate></TimePeriod><Type>1</Type><DayWorking>1</DayWorking></Exception>
            </Exceptions></Calendar>"#;
        let p = read_mspdi(&project(cal, "", TASK), "x").unwrap();
        assert_eq!(
            days_off(&p, d(2026, 1, 1), d(2028, 12, 31)),
            vec![d(2026, 1, 6), d(2026, 1, 13), d(2026, 1, 20), d(2026, 5, 25), d(2026, 12, 25), d(2027, 5, 31), d(2028, 12, 25)]
        );
    }

    #[test]
    fn derived_calendars_inherit_from_their_base() {
        let cal = r#"<Calendar><UID>2</UID><Name>Std</Name><IsBaseCalendar>1</IsBaseCalendar><BaseCalendarUID>-1</BaseCalendarUID><Exceptions>
            <Exception><TimePeriod><FromDate>2026-03-02T00:00:00</FromDate><ToDate>2026-03-03T23:59:00</ToDate></TimePeriod><Type>1</Type><DayWorking>0</DayWorking></Exception>
            </Exceptions></Calendar>
            <Calendar><UID>3</UID><Name>Ana</Name><IsBaseCalendar>0</IsBaseCalendar><BaseCalendarUID>2</BaseCalendarUID>
            <WeekDays><WeekDay><DayType>6</DayType><DayWorking>1</DayWorking><WorkingTimes><WorkingTime><FromTime>08:00:00</FromTime><ToTime>12:00:00</ToTime></WorkingTime></WorkingTimes></WeekDay></WeekDays>
            <Exceptions><Exception><TimePeriod><FromDate>2026-03-02T00:00:00</FromDate><ToDate>2026-03-02T23:59:00</ToDate></TimePeriod><Type>1</Type><DayWorking>1</DayWorking>
            <WorkingTimes><WorkingTime><FromTime>22:00:00</FromTime><ToTime>00:00:00</ToTime></WorkingTime></WorkingTimes></Exception></Exceptions></Calendar>"#;
        let res = "<Resources><Resource><UID>1</UID><ID>1</ID><Name>Ana</Name><Type>1</Type><CalendarUID>3</CalendarUID></Resource></Resources>";
        let xml = project(cal, "", TASK).replace("<CalendarUID>1</CalendarUID>", "<CalendarUID>2</CalendarUID>").replace("</Tasks>", &format!("</Tasks>{res}"));
        let p = read_mspdi(&xml, "x").unwrap();
        assert_eq!(p.calendar_uid, 2);
        assert_eq!(p.resources[0].calendar, Some(3));
        let ana = p.cal(3);
        assert_eq!(ana.day_minutes(d(2026, 3, 6)), 240); // Friday
        assert_eq!(ana.day_minutes(d(2026, 3, 2)), 120); // her own exception wins
        assert_eq!(ana.day_minutes(d(2026, 3, 3)), 0); // the base calendar's holiday
        // and it all comes back the same
        let back = read_mspdi(&write_mspdi(&p), "x").unwrap();
        assert_eq!(back.calendars, p.calendars);
        assert_eq!(back.resources[0].calendar, Some(3));
    }

    #[test]
    fn tasks_before_the_project_start_keep_their_dates() {
        let p = read_mspdi(&project("", "<StartDate>2026-03-02T08:00:00</StartDate>", TASK), "x").unwrap();
        assert_eq!(p.tasks[0].start.date(), d(2026, 1, 5));
        assert_eq!(p.tasks[0].finish.date(), d(2026, 1, 9));
    }

    #[test]
    fn day_length_and_lag_formats() {
        let tasks = "<Task><UID>1</UID><ID>1</ID><Name>A</Name><Start>2026-01-05T08:00:00</Start><Duration>PT37H30M0S</Duration></Task>
            <Task><UID>2</UID><ID>2</ID><Name>B</Name><Start>2026-01-05T08:00:00</Start><Duration>PT7H30M0S</Duration>
              <PredecessorLink><PredecessorUID>1</PredecessorUID><Type>1</Type><LinkLag>500</LinkLag><LagFormat>19</LagFormat></PredecessorLink></Task>
            <Task><UID>3</UID><ID>3</ID><Name>C</Name><Start>2026-01-05T08:00:00</Start><Duration>PT7H30M0S</Duration>
              <PredecessorLink><PredecessorUID>1</PredecessorUID><Type>1</Type><LinkLag>100800</LinkLag><LagFormat>8</LagFormat></PredecessorLink></Task>";
        let p = read_mspdi(&project("", "<MinutesPerDay>450</MinutesPerDay>", tasks), "x").unwrap();
        assert_eq!(p.minutes_per_day, 450);
        assert_eq!(p.tasks[0].duration, 5 * 450);
        assert_eq!(p.fmt_dur(p.tasks[0].duration), "5 days");
        assert_eq!(p.tasks[1].duration, 450);
        assert_eq!(p.tasks[1].preds[0].lag, 5 * 450 / 2); // 50 % of 5 days
        assert_eq!(p.tasks[2].preds[0].lag, 5 * 450); // 7 elapsed days = 1 working week
    }

    #[test]
    fn constraints_deadlines_actuals_and_assignments() {
        let tasks = "<Task><UID>1</UID><ID>1</ID><Name>A</Name><Start>2026-01-05T08:00:00</Start><Duration>PT16H0M0S</Duration><Type>2</Type><EffortDriven>1</EffortDriven>
              <PercentComplete>50</PercentComplete><ActualStart>2026-01-05T10:00:00</ActualStart><Deadline>2026-01-09T17:00:00</Deadline><Priority>700</Priority></Task>
            <Task><UID>2</UID><ID>2</ID><Name>B</Name><Start>2026-01-14T08:00:00</Start><Duration>PT8H0M0S</Duration><ConstraintType>2</ConstraintType><ConstraintDate>2026-01-14T08:00:00</ConstraintDate></Task>
            <Task><UID>3</UID><ID>3</ID><Name>C</Name><Start>2026-01-08T08:00:00</Start><Duration>PT8H0M0S</Duration><ConstraintType>7</ConstraintType><ConstraintDate>2026-01-08T17:00:00</ConstraintDate>
              <PredecessorLink><PredecessorUID>1</PredecessorUID><Type>1</Type></PredecessorLink></Task>
            </Tasks><Resources><Resource><UID>1</UID><ID>1</ID><Name>R</Name><Type>1</Type><MaxUnits>1</MaxUnits></Resource>
              <Resource><UID>2</UID><ID>2</ID><Name>Steel</Name><Type>0</Type></Resource></Resources>
            <Assignments><Assignment><UID>1</UID><TaskUID>1</TaskUID><ResourceUID>1</ResourceUID><Units>0.5</Units><Work>PT8H0M0S</Work></Assignment>
              <Assignment><UID>2</UID><TaskUID>1</TaskUID><ResourceUID>2</ResourceUID><Units>12</Units></Assignment></Assignments><Tasks>";
        let p = read_mspdi(&project("", "", tasks), "x").unwrap();
        let a = &p.tasks[0];
        assert_eq!((a.task_type, a.effort_driven, a.priority), (TaskType::FixedWork, true, 700));
        assert_eq!(a.actual_start, Some(d(2026, 1, 5).and_hms_opt(10, 0, 0).unwrap()));
        assert_eq!(a.start, d(2026, 1, 5).and_hms_opt(10, 0, 0).unwrap());
        assert_eq!(a.deadline, Some(d(2026, 1, 9).and_hms_opt(17, 0, 0).unwrap()));
        assert_eq!(a.assignments, vec![Assignment::new(1, 0.5, 480), Assignment::new(2, 12.0, 0)]);
        assert_eq!(p.resource_names(a), "R[50%], Steel[12]");
        assert_eq!((p.tasks[1].constraint_kind(), p.tasks[1].start), (ConstraintType::Mso, d(2026, 1, 14).and_hms_opt(8, 0, 0).unwrap()));
        assert_eq!(p.tasks[2].constraint_kind(), ConstraintType::Fnlt);
        // everything survives a round trip
        let back = read_mspdi(&write_mspdi(&p), "x").unwrap();
        for (x, y) in p.tasks.iter().zip(&back.tasks) {
            assert_eq!((x.constraint_kind(), x.constraint, x.deadline, x.actual_start, x.actual_finish), (y.constraint_kind(), y.constraint, y.deadline, y.actual_start, y.actual_finish));
            assert_eq!((x.task_type, x.effort_driven, x.priority, &x.assignments), (y.task_type, y.effort_driven, y.priority, &y.assignments));
            assert_eq!((x.start, x.finish), (y.start, y.finish), "{}", x.name);
        }
    }

    #[test]
    fn export_reads_back() {
        let mut p = Project::sample(d(2026, 12, 4));
        p.tasks[1].notes = "bad\u{1}char & <tag>".into();
        for (a, b) in [(d(2026, 12, 24), d(2026, 12, 25)), (d(2026, 12, 31), d(2026, 12, 31))] {
            p.calendars[0].exceptions.push(CalException { name: "Holiday".into(), from: a, to: b, periods: vec![] });
        }
        p.status_date = Some(d(2026, 12, 1));
        p.custom_fields.push(CustomField { name: "Owner".into(), field: "Text2".into(), field_id: 0x0B40_0000 + 54, numeric: false });
        p.set_custom_value(2, 0, "Ops".into());
        p.schedule();
        let xml = write_mspdi(&p);
        assert!(xml.contains("<FromDate>2026-12-24T00:00:00</FromDate><ToDate>2026-12-25T23:59:00</ToDate></TimePeriod><Occurrences>2</Occurrences>"));
        assert!(xml.contains("<FieldName>Text2</FieldName>"));
        let back = read_mspdi(&xml, "x").unwrap();
        assert_eq!(back.calendars, p.calendars);
        assert_eq!(back.status_date, p.status_date);
        assert_eq!(back.tasks[1].notes, "badchar & <tag>");
        assert_eq!(back.custom_value(2, 0), "Ops");
        for (a, b) in p.tasks.iter().zip(&back.tasks) {
            assert_eq!((a.start, a.finish, a.percent), (b.start, b.finish, b.percent), "{}", a.name);
            assert_eq!(a.constraint_kind(), b.constraint_kind(), "{}", a.name);
        }
    }

    /// Saved keys that are bookkeeping or view settings, or that are compared in another form.
    pub(crate) const NOT_PLAN_DATA: [(&str, &str); 10] = [
        ("Project.source", "where the file came from, set on load"),
        ("Project.next_uid", "id counter, recomputed from the tasks"),
        ("Project.next_res_uid", "id counter, recomputed from the resources"),
        ("Project.holidays", "legacy, moved into the project calendar on load"),
        ("Project.grid_order", "column layout, a view setting"),
        ("Project.grid_hidden", "column layout, a view setting"),
        ("Task.collapsed", "outline display state, a view setting"),
        ("Task.constraint_type", "compared as constraint_kind(): a dated type without a date is ASAP"),
        ("Task.constraint", "compared with constraint_kind(): ASAP and ALAP have no date"),
        ("Task.milestone", "compared as is_milestone(): a zero duration is a milestone too"),
    ];

    pub(crate) fn not_plan_data(ty: &str, key: &str) -> bool {
        NOT_PLAN_DATA.iter().any(|(f, _)| *f == format!("{ty}.{key}"))
    }

    /// A plan with every saved field set to something other than its default.
    pub(crate) fn full_project() -> Project {
        let mut p = Project::sample(d(2026, 12, 4));
        p.manager = "Pat <PM>".into();
        p.currency = "€".into();
        p.status_date = Some(d(2026, 12, 1));
        p.minutes_per_day = 450;
        p.minutes_per_week = 2250;
        p.days_per_month = 21;
        p.custom_fields.push(CustomField { name: "Owner".into(), field: "Text2".into(), field_id: 0x0B40_0000 + 54, numeric: false });
        p.set_custom_value(3, 0, "Ops".into());
        let mut six_days = WorkCalendar::standard(8);
        six_days.name = "Six days".into();
        six_days.week[6] = Some(vec![(480, 720)]);
        p.calendars.push(six_days);
        p.calendar_uid = 8;
        p.calendars.push(WorkCalendar::derived(9, "Night", 8));
        {
            let t = &mut p.tasks[3];
            t.mode = TaskMode::Manual;
            t.manual_start = Some(t.start);
            t.constraint_type = ConstraintType::Snet;
            t.constraint = Some(t.start);
            t.deadline = Some(t.start + chrono::Duration::days(30));
            t.task_type = TaskType::FixedWork;
            t.effort_driven = true;
            t.calendar = Some(9);
            t.ignore_resource_calendar = true;
            t.priority = 900;
            t.notes = "note & <more>".into();
            t.percent = 40;
            t.actual_start = Some(t.start);
            t.preds[0].lag = DAY_MIN;
            t.assignments[0].units = 0.5;
        }
        let mut steel = Resource::new(p.next_res_uid, "Steel");
        steel.kind = ResKind::Material;
        p.next_res_uid += 1;
        p.resources.push(steel);
        p.resources[2].group = "IT".into();
        p.resources[2].max_units = 0.5;
        p.resources[2].cost_per_use = 12.5;
        p.resources[2].calendar = p.ensure_resource_calendar(p.resources[2].uid);
        p.schedule();
        p.set_baseline();
        p.tasks[5].percent = 100;
        p.tasks[5].actual_start = Some(p.tasks[5].start);
        p.tasks[5].actual_finish = Some(p.tasks[5].finish);
        p.schedule();
        p
    }

    /// Project XML files only hold elements Microsoft Project's schema has, where it has them:
    /// Microsoft Project skips anything else, so data written that way is lost there.
    #[test]
    fn export_uses_only_elements_of_the_project_xml_schema() {
        let allowed: HashSet<&str> = include_str!("mspdi_elements.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty()).collect();
        let root = parse_xml(&write_mspdi(&full_project())).unwrap();
        let mut bad = vec![];
        fn walk(n: &Node, allowed: &HashSet<&str>, bad: &mut Vec<String>) {
            for c in &n.children {
                let pair = format!("{}/{}", n.name, c.name);
                if n.name != "#root" && !allowed.contains(pair.as_str()) && !bad.contains(&pair) {
                    bad.push(pair);
                }
                walk(c, allowed, bad);
            }
        }
        walk(&root, &allowed, &mut bad);
        assert!(bad.is_empty(), "not in Microsoft Project's XML schema: {bad:?}");
    }

    /// Every field PlanDeck saves must survive Microsoft Project's XML format, so a plan never holds
    /// data Microsoft Project can't. This compares every key of the saved (.plandeck) form before
    /// and after a round trip through `write_mspdi` and `read_mspdi`, so a new field fails here
    /// until Project XML carries it, or it is listed in `NOT_PLAN_DATA` with the reason.
    #[test]
    fn every_saved_field_survives_project_xml() {
        let skip = not_plan_data;

        let p = full_project();
        let back = read_mspdi(&write_mspdi(&p), "x").unwrap();

        let json = |p: &Project| serde_json::to_value(p).unwrap();
        let (a, b) = (json(&p), json(&back));
        let blank_task = serde_json::to_value(Task::new(1, "", 0)).unwrap();
        let blank_res = serde_json::to_value(Resource::new(1, "")).unwrap();
        let blank = serde_json::to_value(Project::new_blank(d(2020, 1, 1))).unwrap();
        // The fixture must set every saved field, or a new one would pass by staying at its default.
        for k in blank.as_object().unwrap().keys().filter(|k| !skip("Project", k)) {
            assert!(a[k] != blank[k], "set Project.{k} in this test so its round trip is checked");
        }
        for (ty, items, blank) in [("Task", &a["tasks"], &blank_task), ("Resource", &a["resources"], &blank_res)] {
            for k in blank.as_object().unwrap().keys().filter(|k| !skip(ty, k)) {
                let set = items.as_array().unwrap().iter().any(|x| x[k] != blank[k]);
                assert!(set, "set {ty}.{k} on some {ty} in this test so its round trip is checked");
            }
        }
        for (k, v) in a.as_object().unwrap() {
            if skip("Project", k) || k == "tasks" || k == "resources" {
                continue;
            }
            assert_eq!(v, &b[k], "Project.{k} changed after a round trip through Project XML");
        }
        for (ty, list) in [("Task", "tasks"), ("Resource", "resources")] {
            let (xs, ys) = (a[list].as_array().unwrap(), b[list].as_array().unwrap());
            assert_eq!(xs.len(), ys.len(), "number of {list}");
            for (x, y) in xs.iter().zip(ys) {
                for (k, v) in x.as_object().unwrap() {
                    if skip(ty, k) {
                        continue;
                    }
                    // custom values are a list by field index; trailing empty values don't matter
                    let trim = |v: &serde_json::Value| match v.as_array() {
                        Some(l) if k == "custom" => {
                            let n = l.iter().rposition(|s| s != "").map_or(0, |i| i + 1);
                            serde_json::Value::from(l[..n].to_vec())
                        }
                        _ => v.clone(),
                    };
                    assert_eq!(trim(v), trim(&y[k]), "{ty}.{k} of '{}' changed after a round trip through Project XML", x["name"]);
                }
            }
        }
        for (x, y) in p.tasks.iter().zip(&back.tasks) {
            assert_eq!((x.constraint_kind(), x.is_milestone()), (y.constraint_kind(), y.is_milestone()), "{}", x.name);
            if x.constraint_kind().needs_date() {
                assert_eq!(x.constraint, y.constraint, "{}", x.name);
            }
        }
    }
}
