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

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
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
    if start.is_none() {
        start = raw.iter().filter_map(|t| parse_dt(&t.txt("Start"))).min().map(|d| d.date());
    }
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
    // holidays from the project calendar exceptions
    let cal_uid = p.int("CalendarUID");
    if let Some(cals) = p.child("Calendars") {
        for c in cals.all("Calendar") {
            if cal_uid.is_some() && c.int("UID") != cal_uid {
                continue;
            }
            if let Some(ex) = c.child("Exceptions") {
                for e in ex.all("Exception") {
                    if e.int("DayWorking") == Some(1) {
                        continue;
                    }
                    if let Some(tp) = e.child("TimePeriod") {
                        if let (Some(a), Some(b)) = (parse_dt(&tp.txt("FromDate")), parse_dt(&tp.txt("ToDate"))) {
                            let mut d = a.date();
                            let mut guard = 0;
                            while d <= b.date() && guard < 400 {
                                if !is_weekend(d) {
                                    proj.holidays.push(d);
                                }
                                d = d.succ_opt().unwrap();
                                guard += 1;
                            }
                        }
                    }
                }
            }
            // also older style WeekDay entries with DayType 0 and a TimePeriod
            if let Some(wd) = c.child("WeekDays") {
                for w in wd.all("WeekDay") {
                    if w.int("DayType") == Some(0) && w.int("DayWorking") == Some(0) {
                        if let Some(tp) = w.child("TimePeriod") {
                            if let (Some(a), Some(b)) = (parse_dt(&tp.txt("FromDate")), parse_dt(&tp.txt("ToDate"))) {
                                let mut d = a.date();
                                let mut guard = 0;
                                while d <= b.date() && guard < 400 {
                                    if !is_weekend(d) {
                                        proj.holidays.push(d);
                                    }
                                    d = d.succ_opt().unwrap();
                                    guard += 1;
                                }
                            }
                        }
                    }
                }
            }
            break;
        }
    }
    // custom task fields (extended attributes) with their names
    let mut ext_ids: Vec<u32> = vec![];
    if let Some(ea) = p.child("ExtendedAttributes") {
        for a in ea.all("ExtendedAttribute") {
            let id = a.int("FieldID").unwrap_or(0).max(0) as u32;
            if id >> 16 != 0x0B40 || ext_ids.contains(&id) {
                continue;
            }
            let field = a.txt("FieldName");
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
        let st = parse_dt(&t.txt("Start"));
        if t.int("Manual") == Some(1) {
            task.mode = TaskMode::Manual;
            task.manual_start = parse_dt(&t.txt("ManualStart")).or(st);
            if let Some(md) = parse_iso_dur(&t.txt("ManualDuration")) {
                task.duration = md;
            }
        } else {
            task.constraint = st;
        }
        for l in t.all("PredecessorLink") {
            let pu = l.int("PredecessorUID").unwrap_or(-1);
            if pu < 1 {
                continue;
            }
            let lag = l.int("LinkLag").unwrap_or(0) / 10;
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
    let _ = writeln!(s, "<ScheduleFromStart>1</ScheduleFromStart>");
    let _ = writeln!(s, "<StartDate>{}</StartDate>", xdt(p.start_moment()));
    let _ = writeln!(s, "<FinishDate>{}</FinishDate>", xdt(p.finish_date()));
    let _ = writeln!(s, "<CurrencySymbol>{}</CurrencySymbol>", escape(&p.currency));
    let _ = writeln!(s, "<CalendarUID>1</CalendarUID>");
    let _ = writeln!(s, "<DefaultStartTime>08:00:00</DefaultStartTime>");
    let _ = writeln!(s, "<DefaultFinishTime>17:00:00</DefaultFinishTime>");
    let _ = writeln!(s, "<MinutesPerDay>480</MinutesPerDay>");
    let _ = writeln!(s, "<MinutesPerWeek>2400</MinutesPerWeek>");
    let _ = writeln!(s, "<DaysPerMonth>20</DaysPerMonth>");
    let _ = writeln!(s, "<DurationFormat>7</DurationFormat>");
    let _ = writeln!(s, "<NewTasksAreManual>0</NewTasksAreManual>");
    let ext: Vec<(usize, &CustomField)> = p.custom_fields.iter().enumerate().filter(|(_, f)| f.field_id != 0).collect();
    if !ext.is_empty() {
        let _ = writeln!(s, "<ExtendedAttributes>");
        for (_, f) in &ext {
            let _ = writeln!(
                s,
                "<ExtendedAttribute><FieldID>{}</FieldID><FieldName>{}</FieldName><Alias>{}</Alias></ExtendedAttribute>",
                f.field_id,
                escape(&f.field),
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
    if !p.holidays.is_empty() {
        let _ = writeln!(s, "<Exceptions>");
        for h in &p.holidays {
            let _ = writeln!(
                s,
                "<Exception><EnteredByOccurrences>0</EnteredByOccurrences><TimePeriod><FromDate>{}T00:00:00</FromDate><ToDate>{}T23:59:00</ToDate></TimePeriod><Occurrences>1</Occurrences><Name>Holiday</Name><Type>1</Type><DayWorking>0</DayWorking></Exception>",
                h.format("%Y-%m-%d"),
                h.format("%Y-%m-%d")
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
        let _ = write!(s, "<Task><UID>{}</UID><ID>{}</ID><Name>{}</Name>", t.uid, i + 1, escape(&t.name));
        let _ = write!(s, "<Manual>{}</Manual>", if t.mode == TaskMode::Manual { 1 } else { 0 });
        let _ = write!(s, "<Type>1</Type><IsNull>0</IsNull>");
        let _ = write!(s, "<WBS>{}</WBS><OutlineNumber>{}</OutlineNumber><OutlineLevel>{}</OutlineLevel>", wbs[i], wbs[i], t.level);
        let _ = write!(s, "<Priority>500</Priority><Start>{}</Start><Finish>{}</Finish>", xdt(t.start), xdt(t.finish));
        let _ = write!(s, "<Duration>{}</Duration>", iso_dur(t.duration));
        if t.mode == TaskMode::Manual {
            let _ = write!(s, "<ManualStart>{}</ManualStart><ManualFinish>{}</ManualFinish><ManualDuration>{}</ManualDuration>", xdt(t.start), xdt(t.finish), iso_dur(t.duration));
        }
        let _ = write!(s, "<DurationFormat>7</DurationFormat>");
        let _ = write!(s, "<Work>{}</Work>", iso_dur((rollup[i].1 * 60.0).round() as i64));
        let _ = write!(s, "<Milestone>{}</Milestone><Summary>{}</Summary>", if t.is_milestone() { 1 } else { 0 }, if t.summary { 1 } else { 0 });
        let _ = write!(s, "<Critical>{}</Critical>", if t.critical { 1 } else { 0 });
        let _ = write!(s, "<Cost>{:.2}</Cost>", rollup[i].0);
        let _ = write!(s, "<PercentComplete>{}</PercentComplete>", t.percent);
        if let (Some(c), TaskMode::Auto) = (t.constraint, t.mode) {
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
            let _ = write!(s, "<Baseline><Number>0</Number><Start>{}</Start><Finish>{}</Finish></Baseline>", xdt(bs), xdt(bf));
        }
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
            let _ = writeln!(
                s,
                "<Assignment><UID>{}</UID><TaskUID>{}</TaskUID><ResourceUID>{}</ResourceUID><PercentWorkComplete>{}</PercentWorkComplete><Start>{}</Start><Finish>{}</Finish><Units>1</Units><Work>{}</Work></Assignment>",
                auid,
                t.uid,
                r,
                t.percent,
                xdt(t.start),
                xdt(t.finish),
                iso_dur(t.duration)
            );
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
