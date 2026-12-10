//! Project XML (MSPDI) import/export, with a tiny XML tree parser.

pub use crate::csv::write_csv;
use crate::model::*;
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Write as _};

#[derive(Debug, Default, Clone)]
pub struct Node { pub name: String, pub text: String, pub children: Vec<Node> }

impl Node {
    pub fn child(&self, n: &str) -> Option<&Node> { self.children.iter().find(|c| c.name == n) }
    pub fn all<'a>(&'a self, n: &'a str) -> impl Iterator<Item = &'a Node> + 'a { self.children.iter().filter(move |c| c.name == n) }
    fn sub<'a>(&'a self, a: &str, b: &'a str) -> impl Iterator<Item = &'a Node> + 'a { self.child(a).into_iter().flat_map(move |x| x.all(b)) }
    pub fn txt(&self, n: &str) -> String { self.child(n).map(|c| c.text.trim().to_string()).unwrap_or_default() }
    pub fn txt_as_is(&self, n: &str) -> String { self.child(n).map(|c| c.text.clone()).unwrap_or_default() }
    pub fn int(&self, n: &str) -> Option<i64> { let t = self.txt(n); t.parse().ok().or_else(|| t.parse::<f64>().ok().map(|f| f as i64)) }
    pub fn uid(&self, n: &str) -> Option<u32> { self.int(n).filter(|u| (0..=i32::MAX as i64).contains(u)).map(|u| u as u32) }
    pub fn num(&self, n: &str) -> Option<f64> { self.txt(n).parse().ok().filter(|v: &f64| v.is_finite()) }
}

pub(crate) const MAX_SPAN: i64 = 300 * 366 * 1440;
pub(crate) fn span(min: f64) -> i64 { if min.is_nan() { 0 } else { min.round().clamp(-MAX_SPAN as f64, MAX_SPAN as f64) as i64 } }

fn unescape(s: &str) -> String {
    if !s.contains('&') { return s.to_string(); }
    let (mut out, mut rest) = (String::with_capacity(s.len()), s);
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]); rest = &rest[i..];
        if let Some(j) = rest.bytes().take(12).position(|b| b == b';') {
            let rep = match &rest[1..j] {
                "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''),
                e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
                e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32), _ => None,
            };
            if let Some(c) = rep { out.push(c); rest = &rest[j + 1..]; continue; }
        }
        out.push('&'); rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"), '<' => out.push_str("&lt;"), '>' => out.push_str("&gt;"), '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"), '\t' | '\n' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {} c => out.push(c),
        }
    }
    out
}

fn parse_time(s: &str, end: bool) -> Option<u16> {
    let mut it = s.trim().split(':');
    let (h, m): (u16, u16) = (it.next()?.trim().parse().ok()?, it.next().unwrap_or("0").trim().parse().ok()?);
    (h <= 24 && m < 60).then(|| { let v = h * 60 + m; if end && v == 0 { 1440 } else { v.min(1440) } })
}
fn day_periods(n: &Node, fallback_std: bool) -> Periods {
    if n.int("DayWorking") != Some(1) { return vec![]; }
    let mut out: Periods = n.sub("WorkingTimes", "WorkingTime")
        .filter_map(|w| parse_time(&w.txt("FromTime"), false).zip(parse_time(&w.txt("ToTime"), true)).filter(|(a, b)| b > a)).collect();
    crate::calendar::normalize(&mut out);
    if fallback_std && out.is_empty() { crate::calendar::standard_day() } else { out }
}

fn read_calendars(p: &Node) -> Vec<WorkCalendar> {
    let mut out = vec![];
    for c in p.sub("Calendars", "Calendar") {
        let Some(uid) = c.uid("UID") else { continue };
        let base = c.uid("BaseCalendarUID").filter(|b| *b != uid);
        let is_base = c.int("IsBaseCalendar").map_or(base.is_none(), |v| v == 1);
        let mut cal = WorkCalendar { uid, name: c.txt("Name"), base: (!is_base).then_some(base).flatten(), week: Default::default(), exceptions: vec![] };
        let mut found: Vec<(String, Vec<NaiveDate>, Periods)> = vec![];
        for w in c.sub("WeekDays", "WeekDay") {
            let (day, periods) = (w.int("DayType").unwrap_or(-1), day_periods(w, true));
            if (1..=7).contains(&day) { cal.week[(day - 1) as usize] = Some(periods); }
            else if day == 0 { found.push(("Exception".into(), exception_days(w), periods)); }
        }
        for e in c.sub("Exceptions", "Exception") {
            let name = e.txt("Name");
            found.push((if name.is_empty() { "Exception".into() } else { name }, exception_days(e), day_periods(e, true)));
        }
        for w in c.sub("WorkWeeks", "WorkWeek") {
            let Some((from, to)) = w.child("TimePeriod").and_then(|tp| parse_dt(&tp.txt("FromDate")).zip(parse_dt(&tp.txt("ToDate")))) else { continue };
            let mut days_of: [Option<Periods>; 7] = Default::default();
            for d in w.sub("WeekDays", "WeekDay") { if let Some(day @ 1..=7) = d.int("DayType") { days_of[(day - 1) as usize] = Some(day_periods(d, false)); } }
            let (name, mut d, to) = (w.txt("Name"), from.date(), to.date().min(from.date() + chrono::Duration::days(366 * 20)));
            while d <= to {
                if let Some(p) = &days_of[d.weekday().num_days_from_sunday() as usize] { found.push((name.clone(), vec![d], p.clone())); }
                d += chrono::Duration::days(1);
            }
        }
        let mut seen = HashSet::new();
        for (name, days, periods) in found {
            let mut days: Vec<NaiveDate> = days.into_iter().filter(|d| seen.insert(*d)).collect();
            days.sort(); days.dedup();
            for d in days {
                match cal.exceptions.last_mut() {
                    Some(e) if e.name == name && e.periods == periods && e.to.succ_opt() == Some(d) => e.to = d,
                    _ => cal.exceptions.push(CalException { name: name.clone(), from: d, to: d, periods: periods.clone() }),
                }
            }
        }
        cal.exceptions.sort_by_key(|e| e.from); cal.fill_base_defaults(); out.push(cal);
    }
    out
}

fn exception_days(e: &Node) -> Vec<NaiveDate> {
    let (mut out, kind, every, last_pos) = (vec![], e.int("Type").unwrap_or(1), e.int("Period").unwrap_or(1).max(1), e.int("MonthPosition") == Some(4));
    let wd = |d: NaiveDate| d.weekday().num_days_from_sunday();
    for tp in e.all("TimePeriod") {
        let Some((from, to)) = parse_dt(&tp.txt("FromDate")).zip(parse_dt(&tp.txt("ToDate"))).map(|(a, b)| (a.date(), b.date())).filter(|(a, b)| b >= a) else { continue };
        let span = (to - from).num_days().min(366 * 60);
        let months = |d: NaiveDate| (d.year() - from.year()) as i64 * 12 + d.month0() as i64 - from.month0() as i64;
        let nth = |d: NaiveDate| (d.day0() / 7 + 1, (d + chrono::Duration::days(7)).month() != d.month());
        let by_pos = |d: NaiveDate| wd(d) == wd(from) && if last_pos { nth(d).1 } else { nth(d).0 == nth(from).0 };
        let mut mask = e.int("DaysOfWeek").unwrap_or(0) as u32;
        if mask & (1 << wd(from)) == 0 { mask = 1 << wd(from); }
        for k in 0..=span {
            let d = from + chrono::Duration::days(k);
            let hit = match kind {
                2 => d.month() == from.month() && d.day() == from.day(), 3 => d.month() == from.month() && by_pos(d),
                4 => d.day() == from.day() && months(d) % every == 0, 5 => by_pos(d) && months(d) % every == 0,
                6 => mask & (1 << wd(d)) != 0 && ((k + wd(from) as i64) / 7) % every == 0, 1 | 7 => k % every == 0, _ => span <= 31,
            };
            if hit { out.push(d); }
        }
    }
    out
}

const MAX_DEPTH: usize = 256;
pub fn parse_xml(src: &str) -> Result<Node, String> {
    let (mut stack, b, mut i) = (vec![Node { name: "#root".into(), ..Default::default() }], src.as_bytes(), 0);
    while i < b.len() {
        if b[i] != b'<' {
            let end = src[i..].find('<').map_or(b.len(), |j| i + j);
            if let Some(top) = stack.last_mut() { top.text.push_str(&unescape(&src[i..end])); }
            i = end; continue;
        }
        let s = &src[i..];
        if let Some((close, msg)) = if s.starts_with("<?") { Some(("?>", "Unterminated processing instruction")) }
            else if s.starts_with("<!--") { Some(("-->", "Unterminated comment")) }
            else if s.starts_with("<!") && !s.starts_with("<![CDATA[") { Some((">", "Bad declaration")) } else { None }
        { i = s.find(close).map(|j| i + j + close.len()).ok_or(msg)?; continue; }
        if s.starts_with("<![CDATA[") {
            let end = s.find("]]>").map(|j| i + j).ok_or("Unterminated CDATA")?;
            if let Some(top) = stack.last_mut() { top.text.push_str(&src[i + 9..end]); }
            i = end + 3;
        } else if s.starts_with("</") {
            let end = s.find('>').map(|j| i + j).ok_or("Bad end tag")?;
            let node = stack.pop().ok_or("Unbalanced XML")?;
            if stack.is_empty() { return Err("Unbalanced XML".into()); }
            stack.last_mut().unwrap().children.push(node); i = end + 1;
        } else {
            let end = s.find('>').map(|j| i + j).ok_or("Bad tag")?;
            let inner = &src[i + 1..end];
            let node = Node { name: inner.trim_end_matches('/').split_whitespace().next().unwrap_or("").rsplit(':').next().unwrap_or("").into(), ..Default::default() };
            if inner.ends_with('/') { stack.last_mut().unwrap().children.push(node); }
            else if stack.len() > MAX_DEPTH { return Err("This XML file is nested too deeply to be a project file.".into()); }
            else { stack.push(node); }
            i = end + 1;
        }
    }
    while stack.len() > 1 { let n = stack.pop().unwrap(); stack.last_mut().unwrap().children.push(n); }
    Ok(stack.pop().unwrap())
}

fn parse_dt(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok()
        .or_else(|| NaiveDateTime::parse_from_str(s.get(..16).unwrap_or(s), "%Y-%m-%dT%H:%M").ok())
        .filter(|d| date_in_range(d.date()))
}
pub(crate) fn parse_iso_dur(s: &str) -> Option<i64> {
    let rest = s.trim().strip_prefix('-').unwrap_or(s.trim()).strip_prefix('P')?;
    let (dp, tp) = rest.split_once('T').unwrap_or((rest, ""));
    let scan = |part: &str, f: fn(char, f64) -> f64| -> f64 {
        let (mut total, mut num) = (0.0, String::new());
        for c in part.chars() { if c.is_ascii_digit() || c == '.' { num.push(c); } else { total += f(c, num.parse().unwrap_or(0.0)); num.clear(); } }
        total
    };
    Some(span(scan(dp, |c, v| match c { 'Y' => v * 240.0 * DAY_MIN as f64, 'M' => v * 20.0 * DAY_MIN as f64, 'W' => v * WEEK_MIN as f64, 'D' => v * DAY_MIN as f64, _ => 0.0 })
        + scan(tp, |c, v| match c { 'H' => v * 60.0, 'M' => v, 'S' => v / 60.0, _ => 0.0 })))
}
fn custom_from_xml(kind: CustomKind, v: &str, mpd: i64) -> String {
    let (v, num) = (v.trim(), v.trim().parse::<f64>().ok().filter(|n| n.is_finite()));
    match kind {
        CustomKind::Text => v.into(), CustomKind::Number => num.map(fmt_custom_number).unwrap_or_else(|| v.into()),
        CustomKind::Cost => num.map(|n| fmt_custom_number(n / 100.0)).unwrap_or_else(|| v.into()),
        CustomKind::Date => parse_dt(v).map(fmt_custom_date).unwrap_or_else(|| v.into()),
        CustomKind::Duration => parse_iso_dur(v).map(|m| fmt_custom_duration(m, mpd)).unwrap_or_else(|| v.into()),
        CustomKind::Flag => if flag_is_set(v) { FLAG_YES.into() } else { String::new() },
    }
}
fn custom_to_xml(p: &Project, kind: CustomKind, v: &str) -> Option<(String, Option<u16>)> {
    let v = v.trim();
    if v.is_empty() { return None; }
    let num = || v.replace(',', "").parse::<f64>().ok().filter(|n| n.is_finite());
    match kind {
        CustomKind::Text => Some((v.into(), None)), CustomKind::Number => num().map(|n| (fmt_num(n), None)),
        CustomKind::Cost => num().map(|n| (fmt_num((n * 100.0).round()), None)),
        CustomKind::Date => parse_datetime(v).map(|(d, t)| (xdt(d.and_time(t.unwrap_or_default())), None)),
        CustomKind::Duration => p.parse_dur(v).map(|m| (iso_dur(m), Some(duration_unit(m, p.minutes_per_day)))),
        CustomKind::Flag => flag_is_set(v).then(|| ("1".into(), None)),
    }
}
fn exact(short: String, v: f64) -> String { if short.parse::<f64>() == Ok(v) { short } else { v.to_string() } }
fn iso_dur(min: i64) -> String { format!("PT{}H{}M0S", min / 60, min % 60) }
fn xdt(d: NaiveDateTime) -> String { d.format("%Y-%m-%dT%H:%M:%S").to_string() }
fn is_elapsed(fmt: Option<i64>) -> bool { fmt.is_some_and(|u| (0..64).contains(&u) && crate::mpp::is_elapsed_unit(u as u16)) }

pub fn read_mspdi(src: &str, fallback_name: &str) -> Result<Project, String> {
    let root = parse_xml(src)?;
    let p = root.child("Project").ok_or("This XML file is not a project file (no <Project> element).")?;
    let mut raw: Vec<&Node> = p.sub("Tasks", "Task").filter(|t| t.int("IsNull") != Some(1) && t.int("UID").unwrap_or(-1) >= 0).collect();
    raw.sort_by_key(|t| t.int("ID").unwrap_or(0));
    let dt = |n: &Node, k: &str| parse_dt(&n.txt(k));
    let first_task = raw.iter().filter(|t| t.int("UID") != Some(0)).filter_map(|t| dt(t, "Start")).min().map(|d| d.date());
    let start = match (dt(p, "StartDate").map(|d| d.date()), first_task) { (Some(a), Some(b)) => Some(a.min(b)), (a, b) => a.or(b) }
        .unwrap_or_else(|| chrono::Local::now().date_naive());
    let mut proj = Project::new_blank(start);
    let (title, name, cur) = (p.txt("Title"), p.txt("Name"), p.txt("CurrencySymbol"));
    (proj.start, proj.manager, proj.source, proj.status_date) = (start, p.txt("Manager"), "Project XML".into(), dt(p, "StatusDate").map(|d| d.date()));
    proj.name = if !title.is_empty() { title } else if !name.is_empty() { name.trim_end_matches(".xml").into() } else { fallback_name.into() };
    if !cur.is_empty() { proj.currency = cur; }
    let cals = read_calendars(p);
    if !cals.is_empty() {
        proj.calendars = cals;
        proj.calendar_uid = p.uid("CalendarUID").filter(|u| proj.calendars.iter().any(|c| c.uid == *u && c.is_base()))
            .or_else(|| proj.calendars.iter().find(|c| c.is_base()).map(|c| c.uid)).unwrap_or(proj.calendars[0].uid);
        if !proj.calendars.iter().any(|c| c.is_base()) { let u = proj.alloc_cal_uid(); proj.calendars.push(WorkCalendar::standard(u)); proj.calendar_uid = u; }
    }
    proj.minutes_per_day = p.int("MinutesPerDay").filter(|m| (60..=1440).contains(m)).unwrap_or(DAY_MIN);
    proj.minutes_per_week = p.int("MinutesPerWeek").filter(|m| (60..=10080).contains(m)).unwrap_or(proj.minutes_per_day * 5);
    proj.days_per_month = p.int("DaysPerMonth").filter(|m| (1..=31).contains(m)).unwrap_or(20);
    let (mpw, cal_uids) = (proj.minutes_per_week, proj.calendars.iter().map(|c| c.uid).collect::<HashSet<_>>());
    let cal_ref = |n: &Node| n.uid("CalendarUID").filter(|u| cal_uids.contains(u));
    let mut ext_ids: Vec<u32> = vec![];
    for a in p.sub("ExtendedAttributes", "ExtendedAttribute") {
        let mut field = a.txt("FieldName");
        let id = match a.int("FieldID").unwrap_or(0).max(0) as u32 { 0 => task_field_id(&field).map_or(0, |f| 0x0B40_0000 + f as u32), x => x };
        if id >> 16 != 0x0B40 || ext_ids.contains(&id) { continue; }
        if field.is_empty() { field = task_field_name((id & 0xFFFF) as u16).unwrap_or_default(); }
        let (alias, numeric) = (a.txt("Alias"), matches!(CustomKind::of_field(&field), Some(CustomKind::Number | CustomKind::Cost)));
        let name = if alias.is_empty() { field.clone() } else { alias };
        if !name.is_empty() { ext_ids.push(id); proj.custom_fields.push(CustomField { name, field, field_id: id, numeric }); }
    }
    let (mut pct_lags, mut file_starts, mut used) = (vec![], HashMap::new(), HashSet::new());
    let mut fresh = raw.iter().filter_map(|t| t.uid("UID")).max().unwrap_or(0) + 1;
    for t in &raw {
        let uid = match t.uid("UID") {
            Some(0) => { if proj.name.is_empty() { proj.name = t.txt("Name"); } continue; }
            Some(u) if used.insert(u) => u,
            _ => { fresh += 1; used.insert(fresh - 1); fresh - 1 }
        };
        let dur = parse_iso_dur(&t.txt("Duration")).unwrap_or(0);
        let dur = if is_elapsed(t.int("DurationFormat")) { (dur as f64 * mpw as f64 / (7.0 * 1440.0)).round() as i64 } else { dur };
        let (ct, a_start, st) = (ConstraintType::from_ms(t.int("ConstraintType").unwrap_or(0)), dt(t, "ActualStart"), dt(t, "Start"));
        let mut task = Task {
            uid, name: t.txt_as_is("Name"), duration: dur, level: t.int("OutlineLevel").unwrap_or(1).max(1) as u32,
            percent: t.int("PercentComplete").unwrap_or(0).clamp(0, 100) as u8, milestone: t.int("Milestone") == Some(1),
            notes: t.txt_as_is("Notes"), task_type: TaskType::from_ms(t.int("Type").unwrap_or(0)),
            effort_driven: t.int("EffortDriven") == Some(1), calendar: cal_ref(t), ignore_resource_calendar: t.int("IgnoreResourceCalendar") == Some(1),
            priority: t.int("Priority").filter(|p| (0..=1000).contains(p)).unwrap_or(500) as u32,
            constraint_type: ct, constraint: ct.needs_date().then(|| dt(t, "ConstraintDate")).flatten(),
            deadline: dt(t, "Deadline"), actual_start: a_start, actual_finish: dt(t, "ActualFinish").filter(|_| a_start.is_some()),
            baseline: t.all("Baseline").find(|b| b.int("Number") == Some(0)).and_then(|b| dt(b, "Start").zip(dt(b, "Finish"))), ..Default::default()
        };
        if t.int("Manual") == Some(1) {
            (task.mode, task.manual_start) = (TaskMode::Manual, dt(t, "ManualStart").or(st));
            if let Some(md) = parse_iso_dur(&t.txt("ManualDuration")) { task.duration = md; }
        } else if let Some(st) = st { file_starts.insert(uid, st); }
        for l in t.all("PredecessorLink") {
            let Some(pu) = l.uid("PredecessorUID").filter(|u| *u > 0) else { continue };
            let raw_lag = l.num("LinkLag").unwrap_or(0.0) / 10.0;
            let lag = match l.int("LagFormat").unwrap_or(7) {
                19 | 20 | 51 | 52 => { pct_lags.push((proj.tasks.len(), task.preds.len(), raw_lag)); 0 }
                u if is_elapsed(Some(u)) => span(raw_lag * mpw as f64 / (7.0 * 1440.0)), _ => span(raw_lag),
            };
            task.preds.push(Link { pred: pu, kind: LinkType::from_ms(l.int("Type").unwrap_or(1)), lag });
        }
        if !ext_ids.is_empty() {
            task.custom = vec![String::new(); ext_ids.len()];
            for a in t.all("ExtendedAttribute") {
                if let Some(k) = a.int("FieldID").and_then(|i| u32::try_from(i).ok()).and_then(|id| ext_ids.iter().position(|&x| x == id)) {
                    task.custom[k] = custom_from_xml(proj.custom_fields[k].kind(), &a.txt("Value"), proj.minutes_per_day);
                }
            }
        }
        proj.tasks.push(task);
    }
    let durs: HashMap<u32, i64> = proj.tasks.iter().map(|t| (t.uid, t.duration)).collect();
    for (ti, li, pct) in pct_lags { let l = &mut proj.tasks[ti].preds[li]; l.lag = span(durs.get(&l.pred).copied().unwrap_or(0) as f64 * pct / 100.0); }
    for r in p.sub("Resources", "Resource") {
        let (uid, name) = (r.uid("UID").unwrap_or(0), r.txt("Name"));
        if uid < 1 || name.is_empty() || r.int("IsNull") == Some(1) { continue; }
        let (mut res, ini) = (Resource::new(uid, &name), r.txt("Initials"));
        if !ini.is_empty() { res.initials = ini; }
        (res.group, res.kind) = (r.txt("Group"), ResKind::from_ms(r.int("Type").unwrap_or(1)));
        (res.max_units, res.rate, res.cost_per_use) = (r.num("MaxUnits").unwrap_or(1.0), r.num("StandardRate").unwrap_or(0.0), r.num("CostPerUse").unwrap_or(0.0));
        res.calendar = cal_ref(r).filter(|_| res.kind == ResKind::Work);
        proj.resources.push(res);
    }
    let (kinds, idx) = (proj.resources.iter().map(|r| (r.uid, r.kind)).collect::<HashMap<_, _>>(), proj.rows_by_uid());
    for a in p.sub("Assignments", "Assignment") {
        let (tu, ru) = (a.uid("TaskUID").unwrap_or(0), a.uid("ResourceUID").unwrap_or(0));
        let Some(&kind) = kinds.get(&ru).filter(|_| tu >= 1 && ru >= 1) else { continue };
        if let Some(&i) = idx.get(&tu).filter(|&&i| !proj.tasks[i].has_resource(ru)) {
            let units = a.num("Units").unwrap_or(1.0).max(0.0);
            let work = if kind == ResKind::Work { parse_iso_dur(&a.txt("Work")).unwrap_or_else(|| span(proj.tasks[i].duration as f64 * units)) } else { 0 };
            proj.tasks[i].assignments.push(Assignment::new(ru, units, work));
        }
    }
    proj.finalize_import(&file_starts); Ok(proj)
}

struct XmlWriter(String);
impl XmlWriter {
    fn line(&mut self, s: &str) -> &mut Self { self.0.push_str(s); self.0.push('\n'); self }
    fn tag(&mut self, n: &str, v: impl Display) -> &mut Self { let _ = write!(self.0, "<{n}>{v}</{n}>"); self }
    fn tag_ln(&mut self, n: &str, v: impl Display) -> &mut Self { let _ = writeln!(self.0, "<{n}>{v}</{n}>"); self }
    fn esc(&mut self, n: &str, v: &str) -> &mut Self { self.tag(n, escape(v)) }
    fn opt<T: Display>(&mut self, n: &str, v: Option<T>) -> &mut Self { if let Some(v) = v { self.tag(n, v); } self }
    fn elem(&mut self, n: &str, nl: bool, f: impl FnOnce(&mut Self)) { let _ = write!(self.0, "<{n}>{}", if nl { "\n" } else { "" }); f(self); let _ = writeln!(self.0, "</{n}>"); }
    fn wrap(&mut self, n: &str, f: impl FnOnce(&mut Self)) { let _ = write!(self.0, "<{n}>"); f(self); let _ = write!(self.0, "</{n}>"); }
    fn periods(&mut self, p: &Periods) {
        if p.is_empty() { return; }
        let t = |m: u16| if m >= 1440 { "00:00:00".to_string() } else { format!("{:02}:{:02}:00", m / 60, m % 60) };
        self.wrap("WorkingTimes", |x| for &(a, b) in p { x.wrap("WorkingTime", |x| { x.tag("FromTime", t(a)).tag("ToTime", t(b)); }); });
    }
    fn calendar(&mut self, c: &WorkCalendar) {
        self.elem("Calendar", false, |x| {
            x.tag("UID", c.uid).esc("Name", &c.name).tag("IsBaseCalendar", u8::from(c.is_base())).tag("IsBaselineCalendar", 0).tag("BaseCalendarUID", c.base.map_or(-1, i64::from));
            if c.week.iter().any(|w| w.is_some()) {
                x.wrap("WeekDays", |x| for (d, p) in c.week.iter().enumerate().filter_map(|(d, w)| w.as_ref().map(|p| (d, p))) {
                    x.wrap("WeekDay", |x| { x.tag("DayType", d + 1).tag("DayWorking", u8::from(!p.is_empty())).periods(p); });
                });
            }
            if !c.exceptions.is_empty() {
                x.wrap("Exceptions", |x| for e in &c.exceptions {
                    x.wrap("Exception", |x| {
                        x.tag("EnteredByOccurrences", 0).wrap("TimePeriod", |x| { x.tag("FromDate", e.from.format("%Y-%m-%dT00:00:00")).tag("ToDate", e.to.format("%Y-%m-%dT23:59:00")); });
                        x.tag("Occurrences", (e.to - e.from).num_days() + 1).esc("Name", if e.name.is_empty() { "Exception" } else { &e.name }).tag("Type", 1).tag("DayWorking", u8::from(e.working())).periods(&e.periods);
                    });
                });
            }
        });
    }
}

pub fn write_mspdi(p: &Project) -> String {
    let (mut x, pcal) = (XmlWriter(String::new()), p.calendar());
    x.line(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#).line(r#"<Project xmlns="http://schemas.microsoft.com/project">"#)
        .tag_ln("SaveVersion", 14).tag_ln("Name", format!("{}.xml", escape(&p.name))).tag_ln("Title", escape(&p.name));
    if !p.manager.is_empty() { x.tag_ln("Manager", escape(&p.manager)); }
    x.tag_ln("ScheduleFromStart", 1).tag_ln("StartDate", xdt(p.start_moment())).tag_ln("FinishDate", xdt(p.finish_date()))
        .tag_ln("CurrencySymbol", escape(&p.currency)).tag_ln("CalendarUID", p.calendar_uid)
        .tag_ln("DefaultStartTime", pcal.day_start(p.start).format("%H:%M:%S")).tag_ln("DefaultFinishTime", pcal.day_end(p.start).format("%H:%M:%S"))
        .tag_ln("MinutesPerDay", p.minutes_per_day).tag_ln("MinutesPerWeek", p.minutes_per_week).tag_ln("DaysPerMonth", p.days_per_month).tag_ln("DurationFormat", 7);
    if let Some(sd) = p.status_date { x.tag_ln("StatusDate", xdt(pcal.day_end(sd))); }
    x.tag_ln("NewTasksAreManual", 0);
    let ext: Vec<(usize, &CustomField)> = p.custom_fields.iter().enumerate().filter(|(_, f)| f.field_id >> 16 == 0x0B40).collect();
    if !ext.is_empty() {
        x.elem("ExtendedAttributes", true, |x| for &(_, f) in &ext {
            let field = task_field_name((f.field_id & 0xFFFF) as u16).unwrap_or_else(|| f.field.clone());
            x.elem("ExtendedAttribute", false, |x| { x.tag("FieldID", f.field_id).esc("FieldName", &field).esc("Alias", &f.name); });
        });
    }
    x.elem("Calendars", true, |x| for c in p.calendars.iter().filter(|c| c.is_base()).chain(p.calendars.iter().filter(|c| !c.is_base())) { x.calendar(c); });
    let (wbs, rollup) = (p.wbs_numbers(), p.rollup_cost_work());
    x.elem("Tasks", true, |x| {
        x.elem("Task", false, |x| {
            x.tag("UID", 0).tag("ID", 0).esc("Name", &p.name).tag("Type", 1).tag("IsNull", 0).tag("OutlineNumber", 0)
                .tag("OutlineLevel", 0).tag("Start", xdt(p.start_moment())).tag("Finish", xdt(p.finish_date())).tag("Summary", 1);
        });
        for (i, t) in p.tasks.iter().enumerate() {
            let (manual, tcal) = (t.mode == TaskMode::Manual, p.task_calendar(t));
            x.elem("Task", false, |x| {
                x.tag("UID", t.uid).tag("ID", i + 1).esc("Name", &t.name).tag("Type", if t.summary { 1 } else { t.task_type.to_ms() }).tag("IsNull", 0)
                    .tag("WBS", &wbs[i]).tag("OutlineNumber", &wbs[i]).tag("OutlineLevel", t.level).tag("Priority", t.priority)
                    .tag("Start", xdt(t.start)).tag("Finish", xdt(t.finish)).tag("Duration", iso_dur(t.duration));
                if manual { x.tag("ManualStart", xdt(t.start)).tag("ManualFinish", xdt(t.finish)).tag("ManualDuration", iso_dur(t.duration)); }
                x.tag("DurationFormat", 7).tag("Work", iso_dur((rollup[i].1 * 60.0).round() as i64)).tag("EffortDriven", u8::from(t.effort_driven))
                    .tag("Estimated", 0).tag("Milestone", u8::from(t.is_milestone())).tag("Summary", u8::from(t.summary)).tag("Critical", u8::from(t.critical))
                    .tag("LateStart", xdt(t.late_start)).tag("LateFinish", xdt(t.late_finish)).tag("TotalSlack", t.slack * 10)
                    .tag("PercentComplete", t.percent).tag("Cost", format!("{:.2}", rollup[i].0));
                if !t.summary {
                    let actual = t.actual_duration();
                    x.opt("ActualStart", t.actual_start.or((t.percent > 0).then_some(t.start)).map(xdt))
                        .opt("ActualFinish", t.actual_finish.or((t.percent >= 100).then_some(t.finish)).map(xdt))
                        .tag("ActualDuration", iso_dur(actual)).tag("RemainingDuration", iso_dur(t.duration - actual));
                }
                let kind = t.constraint_kind();
                x.tag("ConstraintType", kind.to_ms()).tag("CalendarUID", t.calendar.map_or(-1, i64::from))
                    .opt("ConstraintDate", kind.needs_date().then_some(t.constraint).flatten().map(xdt))
                    .opt("Deadline", t.deadline.map(xdt)).tag("IgnoreResourceCalendar", u8::from(t.ignore_resource_calendar));
                if !t.notes.is_empty() { x.esc("Notes", &t.notes); }
                for l in &t.preds { x.wrap("PredecessorLink", |x| { x.tag("PredecessorUID", l.pred).tag("Type", l.kind.to_ms()).tag("CrossProject", 0).tag("LinkLag", l.lag * 10).tag("LagFormat", 7); }); }
                for &(k, f) in &ext { if let Some((v, df)) = custom_to_xml(p, f.kind(), p.custom_value(i, k)) { x.wrap("ExtendedAttribute", |x| { x.tag("FieldID", f.field_id).esc("Value", &v).opt("DurationFormat", df); }); } }
                if let Some((bs, bf)) = t.baseline { x.wrap("Baseline", |x| { x.tag("Number", 0).tag("Start", xdt(bs)).tag("Finish", xdt(bf)).tag("Duration", iso_dur(tcal.work_between(bs, bf).max(0))).tag("DurationFormat", 7).tag("EstimatedDuration", 0); }); }
                x.tag("Active", 1).tag("Manual", u8::from(manual));
            });
        }
    });
    x.elem("Resources", true, |x| {
        x.line("<Resource><UID>0</UID><ID>0</ID><Type>1</Type><IsNull>0</IsNull></Resource>");
        for (i, r) in p.resources.iter().enumerate() {
            x.elem("Resource", false, |x| {
                x.tag("UID", r.uid).tag("ID", i + 1).esc("Name", &r.name).tag("Type", r.kind.to_ms()).tag("IsNull", 0)
                    .esc("Initials", &r.initials).esc("Group", &r.group).tag("MaxUnits", exact(format!("{:.2}", r.max_units), r.max_units))
                    .tag("StandardRate", format!("{:.2}", r.rate)).tag("StandardRateFormat", 2).tag("CostPerUse", format!("{:.2}", r.cost_per_use))
                    .opt("CalendarUID", r.calendar.filter(|c| p.calendar_by_uid(*c).is_some()));
            });
        }
    });
    x.elem("Assignments", true, |x| for (auid, (t, a)) in p.tasks.iter().flat_map(|t| t.assignments.iter().map(move |a| (t, a))).enumerate() {
        let (pct, work) = (t.percent.min(100) as i64, p.res_by_uid(a.res).map_or(true, |r| r.kind == ResKind::Work).then_some(a.work));
        x.elem("Assignment", false, |x| {
            x.tag("UID", auid + 1).tag("TaskUID", t.uid).tag("ResourceUID", a.res).tag("PercentWorkComplete", pct)
                .opt("ActualFinish", t.actual_finish.or((pct >= 100).then_some(t.finish)).map(xdt))
                .opt("ActualStart", t.actual_start.or((pct > 0).then_some(t.start)).map(xdt))
                .opt("ActualWork", work.map(|w| iso_dur(w * pct / 100))).tag("Finish", xdt(t.finish))
                .opt("RemainingWork", work.map(|w| iso_dur(w - w * pct / 100)))
                .tag("Start", xdt(t.start)).tag("Units", exact(fmt_num(a.units), a.units)).opt("Work", work.map(iso_dur));
        });
    });
    x.line("</Project>"); x.0
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    fn d(y: i32, m: u32, day: u32) -> NaiveDate { NaiveDate::from_ymd_opt(y, m, day).unwrap() }
    #[test] fn export_reads_back() {
        let mut p = Project::sample(d(2026, 12, 4));
        (p.tasks[1].notes, p.status_date) = ("bad\u{1}char & <tag>".into(), Some(d(2026, 12, 1)));
        p.calendars[0].exceptions.extend([(d(2026, 12, 24), d(2026, 12, 25)), (d(2026, 12, 31), d(2026, 12, 31))].map(|(from, to)| CalException { name: "Holiday".into(), from, to, periods: vec![] }));
        p.custom_fields.push(CustomField { name: "Owner".into(), field: "Text2".into(), field_id: 0x0B40_0000 + 54, numeric: false });
        p.set_custom_value(2, 0, "Ops".into()); p.schedule();
        let xml = write_mspdi(&p);
        assert!(xml.contains("<FromDate>2026-12-24T00:00:00</FromDate><ToDate>2026-12-25T23:59:00</ToDate></TimePeriod><Occurrences>2</Occurrences>") && xml.contains("<FieldName>Text2</FieldName>"));
        let back = read_mspdi(&xml, "x").unwrap();
        assert_eq!((&back.calendars, back.status_date, back.tasks[1].notes.as_str(), back.custom_value(2, 0)), (&p.calendars, p.status_date, "badchar & <tag>", "Ops"));
        for (a, b) in p.tasks.iter().zip(&back.tasks) { assert_eq!((a.start, a.finish, a.percent, a.constraint_kind()), (b.start, b.finish, b.percent, b.constraint_kind()), "{}", a.name); }
    }
    pub(crate) const NOT_PLAN_DATA: [(&str, &str); 10] = [
        ("Project.source", "where the file came from, set on load"), ("Project.next_uid", "id counter, recomputed from the tasks"),
        ("Project.next_res_uid", "id counter, recomputed from the resources"), ("Project.holidays", "legacy, moved into the project calendar on load"),
        ("Project.grid_order", "column layout, a view setting"), ("Project.grid_hidden", "column layout, a view setting"),
        ("Task.collapsed", "outline display state, a view setting"), ("Task.constraint_type", "compared as constraint_kind(): a dated type without a date is ASAP"),
        ("Task.constraint", "compared with constraint_kind(): ASAP and ALAP have no date"), ("Task.milestone", "compared as is_milestone(): a zero duration is a milestone too"),
    ];
    pub(crate) fn not_plan_data(ty: &str, key: &str) -> bool { NOT_PLAN_DATA.iter().any(|(f, _)| *f == format!("{ty}.{key}")) }
    pub(crate) fn full_project() -> Project {
        let mut p = Project::sample(d(2026, 12, 4));
        (p.manager, p.currency, p.status_date, p.minutes_per_day, p.minutes_per_week, p.days_per_month) = ("Pat <PM>".into(), "€".into(), Some(d(2026, 12, 1)), 450, 2250, 21);
        p.custom_fields.push(CustomField { name: "Owner".into(), field: "Text2".into(), field_id: 0x0B40_0000 + 54, numeric: false });
        p.set_custom_value(3, 0, "Ops".into());
        let mut six = WorkCalendar::standard(8); (six.name, six.week[6]) = ("Six days".into(), Some(vec![(480, 720)]));
        p.calendars.extend([six, WorkCalendar::derived(9, "Night", 8)]); p.calendar_uid = 8;
        let t = &mut p.tasks[3]; let s = t.start;
        (t.mode, t.manual_start, t.constraint_type, t.constraint, t.deadline) = (TaskMode::Manual, Some(s), ConstraintType::Snet, Some(s), Some(s + chrono::Duration::days(30)));
        (t.task_type, t.effort_driven, t.calendar, t.ignore_resource_calendar, t.priority) = (TaskType::FixedWork, true, Some(9), true, 900);
        (t.notes, t.percent, t.actual_start, t.preds[0].lag, t.assignments[0].units) = ("note & <more>".into(), 40, Some(s), DAY_MIN, 0.5);
        let mut steel = Resource::new(p.next_res_uid, "Steel"); steel.kind = ResKind::Material; p.next_res_uid += 1; p.resources.push(steel);
        let r = &mut p.resources[2]; (r.group, r.max_units, r.cost_per_use) = ("IT".into(), 0.5, 12.5);
        p.resources[2].calendar = p.ensure_resource_calendar(p.resources[2].uid);
        p.schedule(); p.set_baseline();
        let t = &mut p.tasks[5]; let (s, f) = (t.start, t.finish); (t.percent, t.actual_start, t.actual_finish) = (100, Some(s), Some(f));
        p.schedule(); p
    }
    #[test] fn every_saved_field_survives_project_xml() {
        let p = full_project();
        let back = read_mspdi(&write_mspdi(&p), "x").unwrap();
        let (a, b) = (serde_json::to_value(&p).unwrap(), serde_json::to_value(&back).unwrap());
        let (blank, bt, br) = (serde_json::to_value(Project::new_blank(d(2020, 1, 1))).unwrap(), serde_json::to_value(Task::new(1, "", 0)).unwrap(), serde_json::to_value(Resource::new(1, "")).unwrap());
        for k in blank.as_object().unwrap().keys().filter(|k| !not_plan_data("Project", k)) { assert!(a[k] != blank[k], "set Project.{k}"); }
        for (ty, items, bl) in [("Task", &a["tasks"], &bt), ("Resource", &a["resources"], &br)] {
            for k in bl.as_object().unwrap().keys().filter(|k| !not_plan_data(ty, k)) { assert!(items.as_array().unwrap().iter().any(|x| x[k] != bl[k]), "set {ty}.{k}"); }
        }
        for (k, v) in a.as_object().unwrap().iter().filter(|(k, _)| !not_plan_data("Project", k) && *k != "tasks" && *k != "resources") { assert_eq!(v, &b[k], "Project.{k}"); }
        for (ty, list) in [("Task", "tasks"), ("Resource", "resources")] {
            let (xs, ys) = (a[list].as_array().unwrap(), b[list].as_array().unwrap());
            assert_eq!(xs.len(), ys.len(), "number of {list}");
            for (x, y) in xs.iter().zip(ys) {
                for (k, v) in x.as_object().unwrap().iter().filter(|(k, _)| !not_plan_data(ty, k)) {
                    let trim = |v: &serde_json::Value| match v.as_array() {
                        Some(l) if k == "custom" => serde_json::Value::from(l[..l.iter().rposition(|s| s != "").map_or(0, |i| i + 1)].to_vec()), _ => v.clone(),
                    };
                    assert_eq!(trim(v), trim(&y[k]), "{ty}.{k} of '{}'", x["name"]);
                }
            }
        }
        for (x, y) in p.tasks.iter().zip(&back.tasks) {
            assert_eq!((x.constraint_kind(), x.is_milestone()), (y.constraint_kind(), y.is_milestone()), "{}", x.name);
            if x.constraint_kind().needs_date() { assert_eq!(x.constraint, y.constraint, "{}", x.name); }
        }
    }

    #[test] fn a_malformed_date_is_ignored() {
        let xml = write_mspdi(&Project::sample(d(2026, 12, 4)));
        let bad: String = xml.split("<Start>").enumerate().map(|(k, s)| if k == 0 { s.into() } else { format!("<Start>2026年12月15日{}", &s[s.find("</Start>").unwrap()..]) }).collect();
        assert!(read_mspdi(&bad, "x").is_ok());
    }
    #[test] fn huge_lags_and_durations_are_kept_in_range() {
        let mut p = Project::sample(d(2026, 12, 4)); p.schedule();
        let xml = write_mspdi(&p);
        let set_first = |s: &str, tag: &str, v: &str| {
            let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
            let i = s.find(&open).unwrap() + open.len();
            format!("{}{v}{}", &s[..i], &s[s[i..].find(&close).unwrap() + i..])
        };
        for (lag, fmt) in [("1e30", "7"), ("-1e30", "7"), ("1e30", "20"), ("-99999999999999999999", "8")] {
            assert!(read_mspdi(&set_first(&set_first(&xml, "LinkLag", lag), "LagFormat", fmt), "x").unwrap().tasks.iter().flat_map(|t| &t.preds).all(|l| l.lag.abs() <= MAX_SPAN), "{lag} {fmt}");
        }
        assert!(read_mspdi(&xml.replace("<Duration>PT", "<Duration>PT99999999999999999999999H"), "x").unwrap().tasks.iter().filter(|t| !t.summary).all(|t| t.duration == MAX_SPAN));
    }
    #[test] fn deep_nesting_and_many_ampersands_dont_crash_or_hang() {
        assert!(parse_xml(&"<a>".repeat(100_000)).is_err());
        let amps = "&".repeat(2_000_000);
        assert_eq!((parse_xml(&format!("<a>{amps}</a>")).unwrap().children[0].text.len(), unescape("&amp;&#x41;&#66;&bogus;&").as_str()), (amps.len(), "&AB&bogus;&"));
    }
    #[test] fn times_out_of_range_are_rejected() {
        assert_eq!((parse_time("1093:00:00", false), parse_time("08:75:00", false), parse_time("24:00:00", true), parse_time("00:00:00", true), parse_time("17:30:00", true)),
            (None, None, Some(1440), Some(1440), Some(1050)));
    }
    #[test] fn out_of_range_uids_get_new_ones() {
        let mut p = Project::sample(d(2026, 12, 4)); p.schedule();
        let xml = write_mspdi(&p).replace(&format!("<Task><UID>{}</UID>", p.tasks[0].uid), "<Task><UID>4294967296</UID>")
            .replace(&format!("<Task><UID>{}</UID>", p.tasks[1].uid), "<Task><UID>4294967295</UID>");
        let back = read_mspdi(&xml, "x").unwrap();
        let uids: HashSet<u32> = back.tasks.iter().map(|t| t.uid).collect();
        assert_eq!((back.tasks.len(), back.tasks[0].name.as_str(), uids.len()), (p.tasks.len(), p.tasks[0].name.as_str(), back.tasks.len()));
        assert!(!uids.contains(&0) && back.next_uid > *uids.iter().max().unwrap());
    }
    #[test] fn names_notes_and_units_come_back_exactly() {
        let mut p = Project::sample(d(2026, 12, 4));
        let t = &mut p.tasks[1]; (t.name, t.notes) = ("  Indented name ".into(), " first\r\nsecond\rthird \n".into());
        (p.resources[0].max_units, p.tasks[3].assignments[0].units) = (1.0 / 3.0, 2.0 / 3.0);
        p.schedule();
        let xml = write_mspdi(&p);
        assert!(xml.contains("first&#13;\nsecond&#13;third") && xml.contains("<MaxUnits>0.3333333333333333</MaxUnits>") && xml.contains("<MaxUnits>1.00</MaxUnits>"));
        let back = read_mspdi(&xml, "x").unwrap();
        assert_eq!((&back.tasks[1].name, &back.tasks[1].notes, back.resources[0].max_units, back.tasks[3].assignments[0].units),
            (&p.tasks[1].name, &p.tasks[1].notes, p.resources[0].max_units, p.tasks[3].assignments[0].units));
    }
}
