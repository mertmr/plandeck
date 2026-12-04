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

/// Non-working weekdays of the project calendar: its exceptions and those of the calendars it
/// is based on (an exception in a calendar wins over one in its base calendar).
fn calendar_holidays(p: &Node) -> Vec<NaiveDate> {
    let Some(cals) = p.child("Calendars") else { return vec![] };
    let cals: Vec<&Node> = cals.all("Calendar").collect();
    let by_uid = |u: i64| cals.iter().copied().find(|c| c.int("UID") == Some(u));
    let mut cur = p
        .int("CalendarUID")
        .and_then(by_uid)
        .or_else(|| cals.iter().copied().find(|c| c.int("IsBaseCalendar") == Some(1)))
        .or_else(|| cals.first().copied());
    let mut off: HashSet<NaiveDate> = HashSet::new();
    let mut on: HashSet<NaiveDate> = HashSet::new();
    let mut seen = HashSet::new();
    while let Some(c) = cur {
        if !seen.insert(c.int("UID").unwrap_or(-1)) {
            break;
        }
        let mut found: Vec<(Vec<NaiveDate>, bool)> = vec![];
        if let Some(ex) = c.child("Exceptions") {
            for e in ex.all("Exception") {
                found.push((exception_days(e), e.int("DayWorking") == Some(1)));
            }
        }
        // older files keep exceptions as WeekDay entries with DayType 0
        if let Some(wd) = c.child("WeekDays") {
            for w in wd.all("WeekDay").filter(|w| w.int("DayType") == Some(0)) {
                found.push((exception_days(w), w.int("DayWorking") == Some(1)));
            }
        }
        for (days, working) in found {
            for d in days {
                if !off.contains(&d) && !on.contains(&d) {
                    if working {
                        on.insert(d);
                    } else {
                        off.insert(d);
                    }
                }
            }
        }
        cur = c.int("BaseCalendarUID").filter(|u| *u >= 0).and_then(by_uid);
    }
    let mut v: Vec<NaiveDate> = off.into_iter().filter(|d| !is_weekend(*d)).collect();
    v.sort();
    v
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
    proj.holidays = calendar_holidays(p);
    // Durations are stored in working time; keep the same day counts when the file uses
    // another length of day than PlanDeck's 8 hours.
    let mpd = p.int("MinutesPerDay").filter(|m| (60..=1440).contains(m)).unwrap_or(DAY_MIN);
    let scale = |min: i64| -> i64 {
        if mpd == DAY_MIN {
            min
        } else {
            (min as f64 * DAY_MIN as f64 / mpd as f64).round() as i64
        }
    };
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
    for t in &raw {
        let uid = t.int("UID").unwrap_or(0) as u32;
        if uid == 0 {
            if proj.name.is_empty() {
                proj.name = t.txt("Name");
            }
            continue;
        }
        let dur = scale(parse_iso_dur(&t.txt("Duration")).unwrap_or(0));
        let mut task = Task::new(uid, &t.txt("Name"), dur);
        task.level = t.int("OutlineLevel").unwrap_or(1).max(1) as u32;
        task.percent = t.int("PercentComplete").unwrap_or(0).clamp(0, 100) as u8;
        task.milestone = t.int("Milestone") == Some(1);
        task.notes = t.txt("Notes");
        let st = parse_dt(&t.txt("Start"));
        if t.int("Manual") == Some(1) {
            task.mode = TaskMode::Manual;
            task.manual_start = parse_dt(&t.txt("ManualStart")).or(st);
            if let Some(md) = parse_iso_dur(&t.txt("ManualDuration")) {
                task.duration = scale(md);
            }
        } else {
            task.constraint = st;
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
                4 | 6 | 8 | 10 | 12 | 36 | 38 | 40 | 42 | 44 => (raw_lag * WEEK_MIN as f64 / (7.0 * 1440.0)).round() as i64,
                _ => scale(raw_lag.round() as i64),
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
            proj.resources.push(res);
        }
    }
    let ruids: HashSet<u32> = proj.resources.iter().map(|r| r.uid).collect();
    if let Some(an) = p.child("Assignments") {
        let idx: HashMap<u32, usize> = proj.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
        for a in an.all("Assignment") {
            let tu = a.int("TaskUID").unwrap_or(-1);
            let ru = a.int("ResourceUID").unwrap_or(-1);
            if tu < 1 || ru < 1 || !ruids.contains(&(ru as u32)) {
                continue;
            }
            if let Some(&i) = idx.get(&(tu as u32)) {
                if !proj.tasks[i].resources.contains(&(ru as u32)) {
                    proj.tasks[i].resources.push(ru as u32);
                }
            }
        }
    }
    proj.next_uid = proj.tasks.iter().map(|t| t.uid).max().unwrap_or(0) + 1;
    proj.next_res_uid = proj.resources.iter().map(|r| r.uid).max().unwrap_or(0) + 1;
    proj.relax_import_constraints();
    for t in proj.tasks.iter_mut() {
        if t.summary {
            t.milestone = false;
        }
    }
    proj.schedule();
    Ok(proj)
}

/// Project XML (MSPDI) as Microsoft Project writes it. Elements follow the order of the
/// MSPDI schema, which Microsoft Project expects.
pub fn write_mspdi(p: &Project) -> String {
    let cal = p.calendar();
    let mut s = String::new();
    let _ = writeln!(s, r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    let _ = writeln!(s, r#"<Project xmlns="http://schemas.microsoft.com/project">"#);
    let _ = writeln!(s, "<SaveVersion>14</SaveVersion>");
    let _ = writeln!(s, "<Name>{}.xml</Name>", escape(&p.name));
    let _ = writeln!(s, "<Title>{}</Title>", escape(&p.name));
    if !p.manager.is_empty() {
        let _ = writeln!(s, "<Manager>{}</Manager>", escape(&p.manager));
    }
    let _ = writeln!(s, "<ScheduleFromStart>1</ScheduleFromStart>");
    let _ = writeln!(s, "<StartDate>{}</StartDate>", xdt(p.start_moment()));
    let _ = writeln!(s, "<FinishDate>{}</FinishDate>", xdt(p.finish_date()));
    let _ = writeln!(s, "<CurrencySymbol>{}</CurrencySymbol>", escape(&p.currency));
    let _ = writeln!(s, "<CalendarUID>1</CalendarUID>");
    let _ = writeln!(s, "<DefaultStartTime>08:00:00</DefaultStartTime>");
    let _ = writeln!(s, "<DefaultFinishTime>17:00:00</DefaultFinishTime>");
    let _ = writeln!(s, "<MinutesPerDay>{DAY_MIN}</MinutesPerDay>");
    let _ = writeln!(s, "<MinutesPerWeek>{WEEK_MIN}</MinutesPerWeek>");
    let _ = writeln!(s, "<DaysPerMonth>20</DaysPerMonth>");
    let _ = writeln!(s, "<DurationFormat>7</DurationFormat>");
    if let Some(sd) = p.status_date {
        let _ = writeln!(s, "<StatusDate>{}T17:00:00</StatusDate>", sd.format("%Y-%m-%d"));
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
    // calendar
    let _ = writeln!(s, "<Calendars><Calendar><UID>1</UID><Name>Standard</Name><IsBaseCalendar>1</IsBaseCalendar><BaseCalendarUID>-1</BaseCalendarUID><WeekDays>");
    for day in 1..=7 {
        if day == 1 || day == 7 {
            let _ = writeln!(s, "<WeekDay><DayType>{day}</DayType><DayWorking>0</DayWorking></WeekDay>");
        } else {
            let _ = writeln!(s, "<WeekDay><DayType>{day}</DayType><DayWorking>1</DayWorking><WorkingTimes><WorkingTime><FromTime>08:00:00</FromTime><ToTime>12:00:00</ToTime></WorkingTime><WorkingTime><FromTime>13:00:00</FromTime><ToTime>17:00:00</ToTime></WorkingTime></WorkingTimes></WeekDay>");
        }
    }
    let _ = writeln!(s, "</WeekDays>");
    // one exception per run of consecutive days off (as Microsoft Project shows them)
    let mut days = p.holidays.clone();
    days.sort();
    days.dedup();
    let mut runs: Vec<(NaiveDate, NaiveDate)> = vec![];
    for d in days {
        match runs.last_mut() {
            Some((_, end)) if end.succ_opt() == Some(d) => *end = d,
            _ => runs.push((d, d)),
        }
    }
    if !runs.is_empty() {
        let _ = writeln!(s, "<Exceptions>");
        for (a, b) in &runs {
            let _ = writeln!(
                s,
                "<Exception><EnteredByOccurrences>0</EnteredByOccurrences><TimePeriod><FromDate>{}T00:00:00</FromDate><ToDate>{}T23:59:00</ToDate></TimePeriod><Occurrences>{}</Occurrences><Name>Holiday</Name><Type>1</Type><DayWorking>0</DayWorking></Exception>",
                a.format("%Y-%m-%d"),
                b.format("%Y-%m-%d"),
                (*b - *a).num_days() + 1
            );
        }
        let _ = writeln!(s, "</Exceptions>");
    }
    let _ = writeln!(s, "</Calendar></Calendars>");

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
        let _ = write!(s, "<Task><UID>{}</UID><ID>{}</ID><Name>{}</Name>", t.uid, i + 1, escape(&t.name));
        let _ = write!(s, "<Type>1</Type><IsNull>0</IsNull>");
        let _ = write!(s, "<WBS>{}</WBS><OutlineNumber>{}</OutlineNumber><OutlineLevel>{}</OutlineLevel>", wbs[i], wbs[i], t.level);
        let _ = write!(s, "<Priority>500</Priority><Start>{}</Start><Finish>{}</Finish>", xdt(t.start), xdt(t.finish));
        let _ = write!(s, "<Duration>{}</Duration>", iso_dur(t.duration));
        if manual {
            let _ = write!(s, "<ManualStart>{}</ManualStart><ManualFinish>{}</ManualFinish><ManualDuration>{}</ManualDuration>", xdt(t.start), xdt(t.finish), iso_dur(t.duration));
        }
        let _ = write!(s, "<DurationFormat>7</DurationFormat>");
        let _ = write!(s, "<Work>{}</Work>", iso_dur((rollup[i].1 * 60.0).round() as i64));
        let _ = write!(s, "<Estimated>0</Estimated>");
        let _ = write!(s, "<Milestone>{}</Milestone><Summary>{}</Summary>", if t.is_milestone() { 1 } else { 0 }, if t.summary { 1 } else { 0 });
        let _ = write!(s, "<Critical>{}</Critical>", if t.critical { 1 } else { 0 });
        let _ = write!(s, "<PercentComplete>{}</PercentComplete>", t.percent);
        let _ = write!(s, "<Cost>{:.2}</Cost>", rollup[i].0);
        if !t.summary {
            // progress as actual and remaining time, which is what Microsoft Project schedules from
            let actual = t.duration * t.percent.min(100) as i64 / 100;
            if t.percent > 0 {
                let _ = write!(s, "<ActualStart>{}</ActualStart>", xdt(t.start));
            }
            if t.percent >= 100 {
                let _ = write!(s, "<ActualFinish>{}</ActualFinish>", xdt(t.finish));
            }
            let _ = write!(s, "<ActualDuration>{}</ActualDuration><RemainingDuration>{}</RemainingDuration>", iso_dur(actual), iso_dur(t.duration - actual));
        }
        if let (Some(c), false) = (t.constraint, manual) {
            let _ = write!(s, "<ConstraintType>4</ConstraintType><ConstraintDate>{}</ConstraintDate>", xdt(c));
        } else {
            let _ = write!(s, "<ConstraintType>0</ConstraintType>");
        }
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
            let bd = (cal.to_w(bf) - cal.to_w(bs)).max(0);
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
        let _ = writeln!(
            s,
            "<Resource><UID>{}</UID><ID>{}</ID><Name>{}</Name><Type>{}</Type><IsNull>0</IsNull><Initials>{}</Initials><Group>{}</Group><MaxUnits>{:.2}</MaxUnits><StandardRate>{:.2}</StandardRate><StandardRateFormat>2</StandardRateFormat><CostPerUse>{:.2}</CostPerUse></Resource>",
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
    }
    let _ = writeln!(s, "</Resources>");
    let _ = writeln!(s, "<Assignments>");
    let mut auid = 1;
    for t in &p.tasks {
        for r in &t.resources {
            let pct = t.percent.min(100) as i64;
            let _ = write!(s, "<Assignment><UID>{}</UID><TaskUID>{}</TaskUID><ResourceUID>{}</ResourceUID><PercentWorkComplete>{}</PercentWorkComplete>", auid, t.uid, r, pct);
            if pct >= 100 {
                let _ = write!(s, "<ActualFinish>{}</ActualFinish>", xdt(t.finish));
            }
            if pct > 0 {
                let _ = write!(s, "<ActualStart>{}</ActualStart>", xdt(t.start));
            }
            // only people (work resources) carry hours of work
            let work = if p.res_by_uid(*r).map_or(true, |x| x.kind == ResKind::Work) { Some(t.duration) } else { None };
            if let Some(w) = work {
                let _ = write!(s, "<ActualWork>{}</ActualWork>", iso_dur(w * pct / 100));
            }
            let _ = write!(s, "<Finish>{}</Finish>", xdt(t.finish));
            if let Some(w) = work {
                let _ = write!(s, "<RemainingWork>{}</RemainingWork>", iso_dur(w - w * pct / 100));
            }
            let _ = write!(s, "<Start>{}</Start><Units>1</Units>", xdt(t.start));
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
mod tests {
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

    #[test]
    fn recurring_exceptions_pick_only_their_days() {
        let cal = r#"<Calendar><UID>1</UID><BaseCalendarUID>2</BaseCalendarUID><Exceptions>
            <Exception><TimePeriod><FromDate>2026-12-25T00:00:00</FromDate><ToDate>2028-12-25T23:59:00</ToDate></TimePeriod><Occurrences>3</Occurrences><Type>2</Type><Month>11</Month><MonthDay>25</MonthDay><DayWorking>0</DayWorking></Exception>
            <Exception><TimePeriod><FromDate>2026-01-06T00:00:00</FromDate><ToDate>2026-01-20T23:59:00</ToDate></TimePeriod><Type>6</Type><Period>1</Period><DaysOfWeek>4</DaysOfWeek><DayWorking>0</DayWorking></Exception>
            <Exception><TimePeriod><FromDate>2026-05-25T00:00:00</FromDate><ToDate>2027-05-31T23:59:00</ToDate></TimePeriod><Type>3</Type><MonthPosition>4</MonthPosition><MonthItem>4</MonthItem><Month>4</Month><DayWorking>0</DayWorking></Exception>
            <Exception><TimePeriod><FromDate>2026-03-02T00:00:00</FromDate><ToDate>2026-03-02T23:59:00</ToDate></TimePeriod><Type>1</Type><DayWorking>1</DayWorking></Exception>
            </Exceptions></Calendar>
            <Calendar><UID>2</UID><Exceptions>
            <Exception><TimePeriod><FromDate>2026-03-02T00:00:00</FromDate><ToDate>2026-03-03T23:59:00</ToDate></TimePeriod><Type>1</Type><DayWorking>0</DayWorking></Exception>
            </Exceptions></Calendar>"#;
        let p = read_mspdi(&project(cal, "", TASK), "x").unwrap();
        assert_eq!(
            p.holidays,
            vec![
                d(2026, 1, 6),
                d(2026, 1, 13),
                d(2026, 1, 20),
                d(2026, 3, 3), // from the base calendar; Mar 2 is made working in the project calendar
                d(2026, 5, 25),
                d(2026, 12, 25),
                d(2027, 5, 31),
                d(2028, 12, 25)
            ]
        );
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
        assert_eq!(p.tasks[0].duration, 5 * DAY_MIN);
        assert_eq!(p.tasks[1].duration, DAY_MIN);
        assert_eq!(p.tasks[1].preds[0].lag, 5 * DAY_MIN / 2); // 50 % of 5 days
        assert_eq!(p.tasks[2].preds[0].lag, WEEK_MIN); // 7 elapsed days = 1 working week
    }

    #[test]
    fn export_reads_back() {
        let mut p = Project::sample(d(2026, 12, 4));
        p.tasks[1].notes = "bad\u{1}char & <tag>".into();
        p.holidays = vec![d(2026, 12, 24), d(2026, 12, 25), d(2026, 12, 31)];
        p.status_date = Some(d(2026, 12, 1));
        p.custom_fields.push(CustomField { name: "Owner".into(), field: "Text2".into(), field_id: 0x0B40_0000 + 54, numeric: false });
        p.set_custom_value(2, 0, "Ops".into());
        p.schedule();
        let xml = write_mspdi(&p);
        assert!(xml.contains("<FromDate>2026-12-24T00:00:00</FromDate><ToDate>2026-12-25T23:59:00</ToDate></TimePeriod><Occurrences>2</Occurrences>"));
        assert!(xml.contains("<FieldName>Text2</FieldName>"));
        let back = read_mspdi(&xml, "x").unwrap();
        assert_eq!(back.holidays, p.holidays);
        assert_eq!(back.status_date, p.status_date);
        assert_eq!(back.tasks[1].notes, "badchar & <tag>");
        assert_eq!(back.custom_value(2, 0), "Ops");
        for (a, b) in p.tasks.iter().zip(&back.tasks) {
            assert_eq!((a.start, a.finish, a.percent), (b.start, b.finish, b.percent), "{}", a.name);
        }
    }
}
