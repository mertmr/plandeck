//! Project data model and Microsoft Project-compatible scheduling engine.

pub use crate::calendar::{Cal, CalException, Periods, WorkCalendar};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Weekday};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

pub const DAY_MIN: i64 = 480;
pub const WEEK_MIN: i64 = DAY_MIN * 5;
pub const UID_LIMIT: u32 = i32::MAX as u32;
pub const FLAG_YES: &str = "Yes";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash)]
pub enum LinkType { FS, SS, FF, SF }

impl LinkType {
    pub const ALL: [Self; 4] = [Self::FS, Self::SS, Self::FF, Self::SF];
    pub fn label(self) -> &'static str { match self { Self::FS => "FS", Self::SS => "SS", Self::FF => "FF", Self::SF => "SF" } }
    pub fn long_label(self) -> &'static str {
        match self {
            Self::FS => "Finish-to-Start (FS)", Self::SS => "Start-to-Start (SS)",
            Self::FF => "Finish-to-Finish (FF)", Self::SF => "Start-to-Finish (SF)",
        }
    }
    pub fn from_ms(n: i64) -> Self { match n { 0 => Self::FF, 2 => Self::SF, 3 => Self::SS, _ => Self::FS } }
    pub fn to_ms(self) -> i64 { match self { Self::FF => 0, Self::FS => 1, Self::SF => 2, Self::SS => 3 } }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Link { pub pred: u32, pub kind: LinkType, pub lag: i64 }

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum TaskMode { #[default] Auto, Manual }

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash, Default)]
pub enum ConstraintType { #[default] Asap, Alap, Mso, Mfo, Snet, Snlt, Fnet, Fnlt }

impl ConstraintType {
    pub const ALL: [Self; 8] = [Self::Asap, Self::Alap, Self::Mso, Self::Mfo, Self::Snet, Self::Snlt, Self::Fnet, Self::Fnlt];
    pub fn label(self) -> &'static str {
        const L: [&str; 8] = [
            "As Soon As Possible", "As Late As Possible", "Must Start On", "Must Finish On",
            "Start No Earlier Than", "Start No Later Than", "Finish No Earlier Than", "Finish No Later Than",
        ];
        L[self as usize]
    }
    pub fn needs_date(self) -> bool { !matches!(self, Self::Asap | Self::Alap) }
    pub fn on_finish(self) -> bool { matches!(self, Self::Mfo | Self::Fnet | Self::Fnlt) }
    pub fn to_ms(self) -> i64 { self as i64 }
    pub fn from_ms(n: i64) -> Self { Self::ALL.get(n as usize).copied().unwrap_or(Self::Asap) }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum TaskType { #[default] FixedUnits, FixedDuration, FixedWork }

impl TaskType {
    pub const ALL: [Self; 3] = [Self::FixedUnits, Self::FixedDuration, Self::FixedWork];
    pub fn label(self) -> &'static str { ["Fixed Units", "Fixed Duration", "Fixed Work"][self as usize] }
    pub fn to_ms(self) -> i64 { self as i64 }
    pub fn from_ms(n: i64) -> Self { Self::ALL.get(n as usize).copied().unwrap_or(Self::FixedUnits) }
}

fn default_task_type() -> TaskType { TaskType::FixedUnits }
fn legacy_constraint_type() -> ConstraintType { ConstraintType::Snet }
fn default_priority() -> u32 { 500 }

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Assignment { pub res: u32, pub units: f64, pub work: i64 }
impl Assignment { pub fn new(res: u32, units: f64, work: i64) -> Self { Self { res, units, work } } }

fn de_assignments<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Assignment>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr { Uid(u32), Full(Assignment) }
    Ok(Vec::<Repr>::deserialize(d)?.into_iter().map(|a| match a {
        Repr::Uid(res) => Assignment { res, units: 1.0, work: -1 },
        Repr::Full(x) => x,
    }).collect())
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Task {
    pub uid: u32,
    pub name: String,
    pub level: u32,
    pub duration: i64,
    pub mode: TaskMode,
    pub manual_start: Option<NaiveDateTime>,
    #[serde(default = "legacy_constraint_type")]
    pub constraint_type: ConstraintType,
    pub constraint: Option<NaiveDateTime>,
    #[serde(default)]
    pub deadline: Option<NaiveDateTime>,
    pub percent: u8,
    #[serde(default)]
    pub actual_start: Option<NaiveDateTime>,
    #[serde(default)]
    pub actual_finish: Option<NaiveDateTime>,
    pub milestone: bool,
    pub preds: Vec<Link>,
    #[serde(alias = "resources", deserialize_with = "de_assignments", default)]
    pub assignments: Vec<Assignment>,
    #[serde(default = "default_task_type")]
    pub task_type: TaskType,
    #[serde(default)]
    pub effort_driven: bool,
    #[serde(default)]
    pub calendar: Option<u32>,
    #[serde(default)]
    pub ignore_resource_calendar: bool,
    #[serde(default = "default_priority")]
    pub priority: u32,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub baseline: Option<(NaiveDateTime, NaiveDateTime)>,
    #[serde(default)]
    pub custom: Vec<String>,
    #[serde(skip)] pub start: NaiveDateTime,
    #[serde(skip)] pub finish: NaiveDateTime,
    #[serde(skip)] pub late_start: NaiveDateTime,
    #[serde(skip)] pub late_finish: NaiveDateTime,
    #[serde(skip)] pub summary: bool,
    #[serde(skip)] pub critical: bool,
    #[serde(skip)] pub slack: i64,
    #[serde(skip)] pub overallocated: bool,
    #[serde(skip)] pub own: Option<OwnValues>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnValues { pub task_type: TaskType, pub duration: i64, pub percent: u8 }

impl Task {
    pub fn new(uid: u32, name: &str, duration: i64) -> Self {
        Self { uid, name: name.to_string(), level: 1, duration, priority: 500, ..Default::default() }
    }
    pub fn is_milestone(&self) -> bool { !self.summary && (self.milestone || self.duration == 0) }
    pub fn constraint_kind(&self) -> ConstraintType {
        if self.constraint_type.needs_date() && self.constraint.is_none() { ConstraintType::Asap } else { self.constraint_type }
    }
    pub fn deadline_missed(&self) -> bool { self.deadline.is_some_and(|d| self.finish > d) }
    pub fn resource_uids(&self) -> impl Iterator<Item = u32> + '_ { self.assignments.iter().map(|a| a.res) }
    pub fn has_resource(&self, uid: u32) -> bool { self.assignments.iter().any(|a| a.res == uid) }
    pub fn actual_duration(&self) -> i64 { (self.duration as f64 * self.percent.min(100) as f64 / 100.0).round() as i64 }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash, Default)]
pub enum ResKind { #[default] Work, Material, Cost }

impl ResKind {
    pub fn label(self) -> &'static str { ["Work", "Material", "Cost"][self as usize] }
    pub fn from_ms(n: i64) -> Self { match n { 0 => Self::Material, 2 => Self::Cost, _ => Self::Work } }
    pub fn to_ms(self) -> i64 { match self { Self::Material => 0, Self::Work => 1, Self::Cost => 2 } }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Resource {
    pub uid: u32,
    pub name: String,
    pub initials: String,
    pub group: String,
    pub kind: ResKind,
    pub max_units: f64,
    pub rate: f64,
    #[serde(default)] pub cost_per_use: f64,
    #[serde(default)] pub calendar: Option<u32>,
    #[serde(skip)] pub overallocated: bool,
}

impl Resource {
    pub fn new(uid: u32, name: &str) -> Self {
        let initials = name.split_whitespace().filter_map(|w| w.chars().next()).collect::<String>().to_uppercase();
        Self { uid, name: name.to_string(), initials, max_units: 1.0, ..Default::default() }
    }
    pub fn assignment_cost(&self, units: f64, work: i64) -> f64 {
        match self.kind {
            ResKind::Work => self.rate * work as f64 / 60.0 + self.cost_per_use,
            ResKind::Material => self.rate * units + self.cost_per_use,
            ResKind::Cost => self.rate + self.cost_per_use,
        }
    }
}

fn one() -> u32 { 1 }
fn default_mpd() -> i64 { DAY_MIN }
fn default_mpw() -> i64 { WEEK_MIN }
fn default_dpm() -> i64 { 20 }

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Project {
    pub name: String,
    #[serde(default)] pub manager: String,
    pub start: NaiveDate,
    #[serde(default)] pub status_date: Option<NaiveDate>,
    pub tasks: Vec<Task>,
    pub resources: Vec<Resource>,
    #[serde(default)] pub calendars: Vec<WorkCalendar>,
    #[serde(default = "one")] pub calendar_uid: u32,
    #[serde(default = "default_mpd")] pub minutes_per_day: i64,
    #[serde(default = "default_mpw")] pub minutes_per_week: i64,
    #[serde(default = "default_dpm")] pub days_per_month: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub holidays: Vec<NaiveDate>,
    #[serde(default)] pub currency: String,
    pub next_uid: u32,
    pub next_res_uid: u32,
    #[serde(default)] pub source: String,
    #[serde(default)] pub custom_fields: Vec<CustomField>,
    #[serde(default)] pub grid_order: Vec<String>,
    #[serde(default)] pub grid_hidden: Vec<String>,
    #[serde(skip)] pub cycle_warning: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct CustomField {
    pub name: String,
    pub field: String,
    #[serde(default)] pub field_id: u32,
    pub numeric: bool,
}

impl CustomField {
    pub fn kind_name(&self) -> String {
        (self.field_id >> 16 == 0x0B40).then(|| task_field_name((self.field_id & 0xFFFF) as u16)).flatten().unwrap_or_else(|| self.field.clone())
    }
    pub fn kind(&self) -> CustomKind {
        CustomKind::of_field(&self.kind_name()).unwrap_or(if self.numeric { CustomKind::Number } else { CustomKind::Text })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CustomKind { Text, Number, Cost, Date, Duration, Flag }

impl CustomKind {
    pub fn of_field(field: &str) -> Option<Self> {
        Some(match field.trim().trim_end_matches(|c: char| c.is_ascii_digit()).to_ascii_lowercase().as_str() {
            "text" => Self::Text, "number" => Self::Number, "cost" => Self::Cost,
            "date" | "start" | "finish" => Self::Date, "duration" => Self::Duration, "flag" => Self::Flag,
            _ => return None,
        })
    }
}

pub fn task_field_name(id: u16) -> Option<String> {
    const LISTS: [(&str, &[u16]); 4] = [
        ("Cost", &[106, 107, 108, 258, 259, 260, 261, 262, 263, 264]),
        ("Start", &[52, 55, 58, 61, 64, 282, 284, 286, 288, 290]),
        ("Finish", &[53, 56, 59, 62, 65, 283, 285, 287, 289, 291]),
        ("Duration", &[103, 104, 105, 275, 276, 277, 278, 279, 280, 281]),
    ];
    match id {
        51 | 54 | 57 | 60 | 63 => Some(format!("Text{}", (id - 51) / 3 + 1)),
        66..=70 => Some(format!("Text{}", id - 60)),
        317..=336 => Some(format!("Text{}", id - 306)),
        87..=91 => Some(format!("Number{}", id - 86)),
        302..=316 => Some(format!("Number{}", id - 296)),
        265..=274 => Some(format!("Date{}", id - 264)),
        72..=81 => Some(format!("Flag{}", id - 71)),
        292..=301 => Some(format!("Flag{}", id - 281)),
        _ => LISTS.iter().find_map(|(p, xs)| xs.iter().position(|&x| x == id).map(|k| format!("{p}{}", k + 1))),
    }
}

pub fn task_field_id(name: &str) -> Option<u16> {
    (0..400u16).find(|&id| task_field_name(id).is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))
}

pub fn duration_units_field(id: u16) -> Option<u16> {
    match id { 103..=105 => Some(id + 80), 275..=281 => Some(id + 62), _ => None }
}

pub fn fmt_custom_date(d: NaiveDateTime) -> String { d.format("%Y-%m-%d %H:%M").to_string() }

pub fn fmt_custom_duration(min: i64, mpd: i64) -> String {
    let mpd = mpd.max(1);
    let exact = |unit: i64| (min as i128 * 100) % unit as i128 == 0;
    if exact(mpd) { fmt_duration_in(min, mpd) }
    else if exact(60) { let h = min as f64 / 60.0; format!("{} {}", fmt_num(h), if h == 1.0 { "hr" } else { "hrs" }) }
    else { format!("{min} mins") }
}

pub fn duration_unit(min: i64, mpd: i64) -> u16 {
    let min = min as i128 * 100;
    if min % mpd.max(1) as i128 == 0 { 7 } else if min % 60 == 0 { 5 } else { 3 }
}

pub fn flag_is_set(s: &str) -> bool {
    matches!(s.trim().to_ascii_lowercase().as_str(), "yes" | "y" | "1" | "-1" | "true" | "x" | "✓" | "on")
}

pub fn fmt_custom_number(v: f64) -> String { format!("{v:.2}").trim_end_matches('0').trim_end_matches('.').to_string() }
pub fn is_weekend(d: NaiveDate) -> bool { matches!(d.weekday(), Weekday::Sat | Weekday::Sun) }
pub fn week_start(d: NaiveDate) -> NaiveDate { d - Duration::days(d.weekday().num_days_from_sunday() as i64) }
pub fn fmt_date(dt: NaiveDateTime) -> String { dt.format("%a %d %b %Y").to_string() }
pub fn fmt_date_short(d: NaiveDate) -> String { d.format("%a %d %b %Y").to_string() }
pub fn fmt_datetime(dt: NaiveDateTime) -> String { dt.format("%a %d %b %Y %H:%M").to_string() }
pub fn date_in_range(d: NaiveDate) -> bool { (1900..=2200).contains(&d.year()) }

pub fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 { format!("{}", v.round() as i64) } else { fmt_custom_number(v) }
}

pub fn fmt_duration_in(min: i64, mpd: i64) -> String {
    let d = min as f64 / mpd.max(1) as f64;
    if d == 1.0 { "1 day".into() } else { format!("{} days", fmt_num(d)) }
}

pub fn fmt_lag_in(min: i64, mpd: i64, mpw: i64) -> String {
    if min == 0 { return String::new(); }
    let (sign, a, mpd) = (if min > 0 { "+" } else { "-" }, min.saturating_abs(), mpd.max(1));
    if mpw > 0 && a % mpw == 0 {
        let w = a / mpw;
        format!("{sign}{w} {}", if w == 1 { "wk" } else { "wks" })
    } else if a % mpd == 0 || a >= mpd {
        let d = a as f64 / mpd as f64;
        format!("{sign}{} {}", fmt_num(d), if d == 1.0 { "day" } else { "days" })
    } else {
        format!("{sign}{} hrs", fmt_num(a as f64 / 60.0))
    }
}

pub fn parse_duration_in(s: &str, mpd: i64, mpw: i64, dpm: i64) -> Option<i64> {
    let s = s.trim().trim_end_matches('?').trim().to_lowercase();
    if s.is_empty() { return None; }
    let num_end = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+'))).unwrap_or(s.len());
    let num: f64 = s[..num_end].replace(',', ".").trim().parse().ok()?;
    let u = s[num_end..].trim();
    let per = if u.starts_with("dk") { 1.0 }
        else if u.starts_with("haf") { mpw as f64 }
        else if u.is_empty() || u.starts_with(['d', 'g']) { mpd as f64 }
        else if u.starts_with("mo") || u.starts_with("ay") { (mpd * dpm) as f64 }
        else if u.starts_with('m') { 1.0 }
        else if u.starts_with(['h', 's']) { 60.0 }
        else if u.starts_with('w') { mpw as f64 }
        else { return None };
    Some((num * per).round() as i64)
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    const FMTS: &[&str] = &[
        "%a %d %b %Y", "%d %b %Y", "%a %d %b %y", "%d %b %y", "%Y-%m-%d",
        "%d.%m.%Y", "%d.%m.%y", "%m/%d/%Y", "%m/%d/%y", "%a %m/%d/%y", "%a %m/%d/%Y", "%b %d %Y", "%b %d, %Y", "%Y/%m/%d",
    ];
    for f in FMTS {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return Some(match d.year() {
                y @ 0..=69 => d.with_year(2000 + y).unwrap_or(d),
                y @ 70..=99 => d.with_year(1900 + y).unwrap_or(d),
                _ => d,
            });
        }
    }
    if let (Some(day), Some(rest)) = (s.get(..10), s.get(10..)) {
        if rest.starts_with('T') || rest.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
            if let Ok(d) = NaiveDate::parse_from_str(day, "%Y-%m-%d") { return Some(d); }
        }
    }
    None
}

pub fn parse_datetime(s: &str) -> Option<(NaiveDate, Option<chrono::NaiveTime>)> {
    let s = s.trim();
    if let Some((d, t)) = s.rsplit_once(' ') {
        if let (Ok(tm), Some(date)) = (chrono::NaiveTime::parse_from_str(t.trim(), "%H:%M"), parse_date(d)) { return Some((date, Some(tm))); }
    }
    if let Some((d, t)) = s.split_once('T') {
        if let Some(date) = parse_date(d) {
            let hm = t.char_indices().nth(5).map_or(t, |(k, _)| &t[..k]);
            if let Ok(tm) = chrono::NaiveTime::parse_from_str(hm, "%H:%M") { return Some((date, Some(tm))); }
        }
    }
    parse_date(s).map(|d| (d, None))
}

pub fn money(v: f64, cur: &str) -> String {
    let cents = (v.abs() * 100.0).round() as i64;
    let mut digits = (cents / 100).to_string();
    let mut out = String::new();
    while digits.len() > 3 { out = format!(",{}{out}", digits.split_off(digits.len() - 3)); }
    format!("{}{}{digits}{out}.{:02}", if v < 0.0 { "-" } else { "" }, if cur.is_empty() { "$" } else { cur }, cents % 100)
}

pub fn fmt_units(u: f64) -> String { format!("{}%", fmt_num((u * 1000.0).round() / 10.0)) }
pub fn fmt_work(min: i64) -> String { format!("{} hrs", fmt_num((min as f64 / 60.0 * 100.0).round() / 100.0)) }

pub fn parse_work(s: &str, mpd: i64, mpw: i64, dpm: i64) -> Option<i64> {
    let t = s.trim().to_lowercase();
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ' ')) {
        return t.replace(',', ".").trim().parse::<f64>().ok().map(|h| (h * 60.0).round() as i64);
    }
    parse_duration_in(&t, mpd, mpw, dpm)
}

pub(crate) fn subtree_end_in(tasks: &[Task], i: usize) -> usize {
    let lvl = tasks[i].level;
    let mut j = i + 1;
    while j < tasks.len() && tasks[j].level > lvl { j += 1; }
    j
}

impl Project {
    pub fn new_blank(mut start: NaiveDate) -> Self {
        while is_weekend(start) { start += Duration::days(1); }
        Self {
            name: "Project1".into(), start, calendars: vec![WorkCalendar::standard(1)], calendar_uid: 1,
            minutes_per_day: DAY_MIN, minutes_per_week: WEEK_MIN, days_per_month: 20, currency: "$".into(),
            next_uid: 1, next_res_uid: 1, ..Default::default()
        }
    }

    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut p: Self = serde_json::from_slice(bytes).map_err(|e| format!("Invalid PlanDeck file: {e}"))?;
        p.normalize_levels();
        p.after_load();
        Ok(p)
    }

    pub fn custom_value(&self, row: usize, k: usize) -> &str {
        self.tasks.get(row).and_then(|t| t.custom.get(k)).map(String::as_str).unwrap_or("")
    }
    pub fn set_custom_value(&mut self, row: usize, k: usize, v: String) {
        if let Some(t) = self.tasks.get_mut(row) {
            if t.custom.len() <= k { t.custom.resize(k + 1, String::new()); }
            t.custom[k] = v;
        }
    }

    pub fn custom_input(&self, k: usize, text: &str) -> Result<String, &'static str> {
        let Some(f) = self.custom_fields.get(k) else { return Ok(text.to_string()) };
        let t = text.trim();
        if t.is_empty() { return Ok(String::new()); }
        match f.kind() {
            CustomKind::Text => Ok(text.to_string()),
            CustomKind::Number => t.trim_end_matches('%').trim().replace(',', ".").parse::<f64>().map(fmt_custom_number).map_err(|_| "This column holds numbers. Enter a number."),
            CustomKind::Cost => t.trim_start_matches(self.currency.as_str()).trim_start_matches('$').trim().replace(',', "").parse::<f64>().map(fmt_custom_number).map_err(|_| "This column holds amounts of money. Enter a number."),
            CustomKind::Date => {
                let (d, time) = parse_datetime(t).ok_or("This column holds dates. Enter a date like 2026-12-07 or 7 Dec 2026.")?;
                let cal = self.calendar();
                let at = time.map(|tm| d.and_time(tm)).unwrap_or_else(|| if f.kind_name().starts_with("Finish") { cal.day_end(d) } else { cal.day_start(d) });
                Ok(fmt_custom_date(at))
            }
            CustomKind::Duration => self.parse_dur(t).map(|m| fmt_custom_duration(m, self.minutes_per_day)).ok_or("This column holds durations. Enter one like 3 days or 4h."),
            CustomKind::Flag => if flag_is_set(t) { Ok(FLAG_YES.into()) }
                else if matches!(t.to_ascii_lowercase().as_str(), "no" | "n" | "0" | "false" | "off") { Ok(String::new()) }
                else { Err("This column is Yes or No.") },
        }
    }

    pub fn after_load(&mut self) {
        if self.calendars.is_empty() {
            let mut c = WorkCalendar::standard(1);
            let mut days = std::mem::take(&mut self.holidays);
            days.sort();
            days.dedup();
            c.exceptions.extend(days.into_iter().map(|d| CalException { name: "Holiday".into(), from: d, to: d, periods: vec![] }));
            self.calendars.push(c);
            self.calendar_uid = 1;
        }
        self.holidays.clear();
        if !self.calendars.iter().any(|c| c.uid == self.calendar_uid) {
            self.calendar_uid = self.calendars.iter().find(|c| c.is_base()).unwrap_or(&self.calendars[0]).uid;
        }
        if !(60..=1440).contains(&self.minutes_per_day) { self.minutes_per_day = DAY_MIN; }
        if !(60..=10080).contains(&self.minutes_per_week) { self.minutes_per_week = self.minutes_per_day * 5; }
        if !(1..=31).contains(&self.days_per_month) { self.days_per_month = 20; }
        self.renumber_huge_uids();
        let span = crate::xmlio::MAX_SPAN;
        for t in &mut self.tasks {
            t.duration = t.duration.clamp(-span, span);
            for l in &mut t.preds { l.lag = l.lag.clamp(-span, span); }
            for a in &mut t.assignments { a.work = a.work.clamp(-span, span); }
        }
        self.drop_dates_out_of_range();
        for k in 0..self.custom_fields.len() {
            let kind = self.custom_fields[k].kind();
            if !matches!(kind, CustomKind::Date | CustomKind::Duration | CustomKind::Flag) { continue; }
            for row in 0..self.tasks.len() {
                let v = self.custom_value(row, k).trim().to_string();
                let fixed = match kind {
                    CustomKind::Duration if v.starts_with('P') => crate::xmlio::parse_iso_dur(&v).map(|m| fmt_custom_duration(m, self.minutes_per_day)),
                    _ => self.custom_input(k, &v).ok(),
                };
                if let Some(f) = fixed.filter(|f| *f != v) { self.set_custom_value(row, k, f); }
            }
        }
        let kinds: HashMap<u32, ResKind> = self.resources.iter().map(|r| (r.uid, r.kind)).collect();
        for t in &mut self.tasks {
            for a in &mut t.assignments {
                if a.work < 0 { a.work = if kinds.get(&a.res) == Some(&ResKind::Work) { (t.duration as f64 * a.units).round() as i64 } else { 0 }; }
            }
        }
        self.schedule();
        let mut fill = false;
        for t in self.tasks.iter_mut().filter(|t| !t.summary) {
            if t.percent > 0 && t.actual_start.is_none() { t.actual_start = Some(t.start); fill = true; }
            if t.percent >= 100 && t.actual_finish.is_none() { t.actual_finish = Some(t.finish); fill = true; }
        }
        if fill { self.schedule(); }
    }

    pub fn resolve_pct_lags(&mut self, pct_lags: &[(usize, usize, f64)]) {
        let rows = self.rows_by_uid();
        for &(ti, li, pct) in pct_lags {
            if let Some(&pi) = rows.get(&self.tasks[ti].preds[li].pred) {
                self.tasks[ti].preds[li].lag = ((self.tasks[pi].duration as f64) * pct / 100.0).round() as i64;
            }
        }
    }

    pub fn finalize_import(&mut self, file_starts: &HashMap<u32, NaiveDateTime>) {
        self.normalize_levels();
        let valid: HashSet<u32> = self.tasks.iter().map(|t| t.uid).collect();
        for t in &mut self.tasks { t.preds.retain(|l| valid.contains(&l.pred)); }
        self.drop_direct_cycles();
        self.next_uid = self.tasks.iter().map(|t| t.uid).max().unwrap_or(0).saturating_add(1);
        self.next_res_uid = self.resources.iter().map(|r| r.uid).max().unwrap_or(0).saturating_add(1);
        self.renumber_huge_uids();
        self.schedule();
        for t in &mut self.tasks { if t.summary { t.milestone = false; } }
        self.keep_file_starts(file_starts);
    }

    pub fn fmt_dur(&self, min: i64) -> String { fmt_duration_in(min, self.minutes_per_day) }
    pub fn parse_dur(&self, s: &str) -> Option<i64> { parse_duration_in(s, self.minutes_per_day, self.minutes_per_week, self.days_per_month) }
    pub fn fmt_lag(&self, min: i64) -> String { fmt_lag_in(min, self.minutes_per_day, self.minutes_per_week) }
    pub fn parse_work(&self, s: &str) -> Option<i64> { parse_work(s, self.minutes_per_day, self.minutes_per_week, self.days_per_month) }

    pub fn calendar(&self) -> Cal { Cal::resolve(&self.calendars, self.calendar_uid) }
    pub fn cal(&self, uid: u32) -> Cal { Cal::resolve(&self.calendars, uid) }
    pub fn calendar_by_uid(&self, uid: u32) -> Option<&WorkCalendar> { self.calendars.iter().find(|c| c.uid == uid) }
    pub fn alloc_cal_uid(&self) -> u32 { self.calendars.iter().map(|c| c.uid).max().unwrap_or(0) + 1 }
    pub fn task_calendar(&self, t: &Task) -> Cal {
        t.calendar.filter(|u| self.calendar_by_uid(*u).is_some()).map_or_else(|| self.calendar(), |u| self.cal(u))
    }
    pub fn calendar_for(&self, task_cal: Option<u32>, res_cal: Option<u32>) -> Cal {
        match (task_cal, res_cal) {
            (Some(t), Some(r)) => self.cal(t).intersect(&self.cal(r)),
            (Some(t), None) => self.cal(t),
            (None, Some(r)) => self.cal(r),
            (None, None) => self.calendar(),
        }
    }
    pub fn ensure_resource_calendar(&mut self, res_uid: u32) -> Option<u32> {
        let ri = self.resources.iter().position(|r| r.uid == res_uid)?;
        if let Some(c) = self.resources[ri].calendar.filter(|u| self.calendar_by_uid(*u).is_some()) { return Some(c); }
        let uid = self.alloc_cal_uid();
        let name = self.resources[ri].name.clone();
        self.calendars.push(WorkCalendar::derived(uid, &name, self.calendar_uid));
        self.resources[ri].calendar = Some(uid);
        Some(uid)
    }

    fn renumber_huge_uids(&mut self) {
        fn remap<T>(items: &mut [T], get: impl Fn(&T) -> u32, set: impl Fn(&mut T, u32)) -> HashMap<u32, u32> {
            let mut map = HashMap::new();
            if !items.iter().any(|x| get(x) > UID_LIMIT) { return map; }
            let mut next = items.iter().map(&get).filter(|&u| u <= UID_LIMIT).max().unwrap_or(0);
            for x in items.iter_mut().filter(|x| get(x) > UID_LIMIT) {
                next += 1;
                map.insert(get(x), next);
                set(x, next);
            }
            map
        }
        let tm = remap(&mut self.tasks, |t| t.uid, |t, u| t.uid = u);
        if !tm.is_empty() { for l in self.tasks.iter_mut().flat_map(|t| &mut t.preds) { if let Some(&n) = tm.get(&l.pred) { l.pred = n; } } }
        let rm = remap(&mut self.resources, |r| r.uid, |r, u| r.uid = u);
        if !rm.is_empty() { for a in self.tasks.iter_mut().flat_map(|t| &mut t.assignments) { if let Some(&n) = rm.get(&a.res) { a.res = n; } } }
        self.next_uid = self.next_uid.clamp(self.tasks.iter().map(|t| t.uid + 1).max().unwrap_or(1), UID_LIMIT + 1);
        self.next_res_uid = self.next_res_uid.clamp(self.resources.iter().map(|r| r.uid + 1).max().unwrap_or(1), UID_LIMIT + 1);
    }

    pub fn alloc_uid(&mut self) -> u32 {
        let u = self.next_uid.max(self.tasks.iter().map(|t| t.uid).max().unwrap_or(0) + 1);
        self.next_uid = u + 1;
        u
    }
    pub fn alloc_res_uid(&mut self) -> u32 {
        let u = self.next_res_uid.max(self.resources.iter().map(|r| r.uid).max().unwrap_or(0) + 1);
        self.next_res_uid = u + 1;
        u
    }
    pub fn index_of_uid(&self, uid: u32) -> Option<usize> { self.tasks.iter().position(|t| t.uid == uid) }
    pub fn res_by_uid(&self, uid: u32) -> Option<&Resource> { self.resources.iter().find(|r| r.uid == uid) }
    fn res_kind(&self, uid: u32) -> ResKind { self.res_by_uid(uid).map_or(ResKind::Work, |r| r.kind) }

    pub fn parents(&self) -> Vec<Option<usize>> {
        let (mut out, mut stack) = (vec![None; self.tasks.len()], Vec::<usize>::new());
        for (i, t) in self.tasks.iter().enumerate() {
            while stack.last().is_some_and(|&top| self.tasks[top].level >= t.level) { stack.pop(); }
            out[i] = stack.last().copied();
            stack.push(i);
        }
        out
    }

    pub fn subtree_end(&self, i: usize) -> usize { subtree_end_in(&self.tasks, i) }

    pub fn selection_roots(&self, rows: &[usize]) -> Vec<usize> {
        let mut sorted: Vec<usize> = rows.iter().copied().filter(|&r| r < self.tasks.len()).collect();
        sorted.sort_unstable();
        sorted.dedup();
        let (mut picked, mut covered) = (vec![], 0);
        for r in sorted {
            if r >= covered { covered = self.subtree_end(r); picked.push(r); }
        }
        picked
    }

    pub fn normalize_levels(&mut self) {
        let mut prev = 0u32;
        for t in &mut self.tasks {
            t.level = t.level.clamp(1, prev + 1);
            prev = t.level;
        }
    }

    pub fn wbs_numbers(&self) -> Vec<String> {
        let (mut c, mut out) = (Vec::<u32>::new(), Vec::with_capacity(self.tasks.len()));
        for t in &self.tasks {
            let l = t.level.max(1) as usize;
            c.resize(l, 0);
            c[l - 1] += 1;
            out.push(c.iter().map(u32::to_string).collect::<Vec<_>>().join("."));
        }
        out
    }

    pub fn creates_cycle(&self, pred_uid: u32, succ_uid: u32) -> bool { self.cycle_check(pred_uid, succ_uid, true) }
    #[cfg(test)]
    pub fn creates_direct_cycle(&self, pred_uid: u32, succ_uid: u32) -> bool { self.cycle_check(pred_uid, succ_uid, false) }

    pub fn drop_direct_cycles(&mut self) {
        let mut node: HashMap<u32, usize> = HashMap::new();
        for u in self.tasks.iter().map(|t| t.uid).chain(self.tasks.iter().flat_map(|t| t.preds.iter().map(|l| l.pred))) {
            let k = node.len();
            node.entry(u).or_insert(k);
        }
        let (nn, mut links, mut first_link) = (node.len(), vec![], Vec::with_capacity(self.tasks.len() + 1));
        let mut out = vec![vec![]; nn];
        for t in &self.tasks {
            first_link.push(links.len());
            for l in &t.preds {
                let (a, b) = (node[&l.pred], node[&t.uid]);
                out[a].push(links.len());
                links.push((a, b));
            }
        }
        first_link.push(links.len());
        let comp = strong_components(nn, &out, &links);
        let (parents, first_idx) = (self.parents(), self.rows_by_uid());
        let is_anc = |anc: u32, uid: u32| -> bool {
            let Some(&i) = first_idx.get(&uid) else { return false };
            let mut j = parents[i];
            while let Some(p) = j { if self.tasks[p].uid == anc { return true; } j = parents[p]; }
            false
        };
        let (mut alive, mut drop, mut seen, mut mark, mut stack) = (vec![true; links.len()], vec![false; links.len()], vec![0u32; nn], 0u32, vec![]);
        for k in 0..self.tasks.len() {
            let (lo, hi) = (first_link[k], first_link[k + 1]);
            alive[lo..hi].fill(false);
            let su = self.tasks[k].uid;
            for li in lo..hi {
                let ((a, b), pred) = (links[li], self.tasks[k].preds[li - lo].pred);
                let mut cycle = pred == su || is_anc(pred, su) || is_anc(su, pred);
                if !cycle && comp[a] == comp[b] {
                    mark += 1;
                    stack.clear();
                    stack.push(b);
                    seen[b] = mark;
                    while let Some(v) = stack.pop() {
                        if v == a { cycle = true; break; }
                        for &e in &out[v] {
                            let w = links[e].1;
                            if alive[e] && comp[w] == comp[b] && seen[w] != mark { seen[w] = mark; stack.push(w); }
                        }
                    }
                }
                drop[li] = cycle;
                alive[li] = !cycle;
            }
        }
        for (k, t) in self.tasks.iter_mut().enumerate() {
            let mut li = first_link[k];
            t.preds.retain(|_| { li += 1; !drop[li - 1] });
        }
    }

    fn cycle_check(&self, pred_uid: u32, succ_uid: u32, through_summaries: bool) -> bool {
        if pred_uid == succ_uid { return true; }
        let parents = self.parents();
        let has_anc = |uid: u32, target: u32| -> bool {
            let Some(mut i) = self.index_of_uid(uid) else { return false };
            while let Some(p) = parents[i] { if self.tasks[p].uid == target { return true; } i = p; }
            false
        };
        if has_anc(succ_uid, pred_uid) || has_anc(pred_uid, succ_uid) { return true; }
        let mut next: HashMap<(u32, u8), Vec<(u32, u8)>> = HashMap::new();
        for (i, t) in self.tasks.iter().enumerate() {
            next.entry((t.uid, 0)).or_default().push((t.uid, 1));
            for l in &t.preds { next.entry((l.pred, 1)).or_default().push((t.uid, 0)); }
            if let (true, Some(p)) = (through_summaries, parents[i]) {
                let pu = self.tasks[p].uid;
                next.entry((pu, 0)).or_default().push((t.uid, 0));
                next.entry((t.uid, 1)).or_default().push((pu, 1));
            }
        }
        let (mut stack, mut seen) = (vec![(succ_uid, 0u8)], HashSet::new());
        while let Some(n) = stack.pop() {
            if n.0 == pred_uid { return true; }
            if seen.insert(n) { if let Some(v) = next.get(&n) { stack.extend(v.iter().copied()); } }
        }
        false
    }

    pub fn task_cost(&self, t: &Task) -> f64 {
        t.assignments.iter().filter_map(|a| self.res_by_uid(a.res).map(|r| r.assignment_cost(a.units, a.work))).sum()
    }
    pub fn task_work(&self, t: &Task) -> i64 {
        t.assignments.iter().filter(|a| self.res_kind(a.res) == ResKind::Work).map(|a| a.work).sum()
    }
    pub fn task_work_hours(&self, t: &Task) -> f64 { self.task_work(t) as f64 / 60.0 }

    pub fn rollup_cost_work(&self) -> Vec<(f64, f64)> {
        let mut out = vec![(0.0, 0.0); self.tasks.len()];
        for i in (0..self.tasks.len()).rev() {
            out[i] = if self.tasks[i].summary {
                (i + 1..self.subtree_end(i)).filter(|&j| !self.tasks[j].summary).fold((0.0, 0.0), |(c, w), j| (c + out[j].0, w + out[j].1))
            } else {
                (self.task_cost(&self.tasks[i]), self.task_work_hours(&self.tasks[i]))
            };
        }
        out
    }

    fn drop_dates_out_of_range(&mut self) {
        let ok = |d: &NaiveDateTime| date_in_range(d.date());
        if !date_in_range(self.start) {
            self.start = self.start.clamp(NaiveDate::from_ymd_opt(1900, 1, 1).unwrap(), NaiveDate::from_ymd_opt(2200, 12, 31).unwrap());
        }
        self.status_date = self.status_date.filter(|d| date_in_range(*d));
        self.holidays.retain(|d| date_in_range(*d));
        for c in &mut self.calendars { c.exceptions.retain(|e| date_in_range(e.from) && date_in_range(e.to)); }
        for t in &mut self.tasks {
            for v in [&mut t.manual_start, &mut t.constraint, &mut t.deadline, &mut t.actual_start, &mut t.actual_finish] { *v = v.filter(ok); }
            t.baseline = t.baseline.filter(|(a, b)| ok(a) && ok(b));
        }
    }

    pub fn finish_date(&self) -> NaiveDateTime { self.tasks.iter().map(|t| t.finish).max().unwrap_or_else(|| self.calendar().day_end(self.start)) }
    pub fn start_moment(&self) -> NaiveDateTime {
        let first = self.calendar().next_start(self.start.and_hms_opt(0, 0, 0).unwrap());
        self.tasks.iter().map(|t| t.start).min().unwrap_or(first).min(first)
    }

    pub fn set_duration(&mut self, i: usize, d: i64) {
        let kinds: HashMap<u32, ResKind> = self.resources.iter().map(|r| (r.uid, r.kind)).collect();
        let d = d.max(0);
        if let (Some(s), Some(_)) = (self.tasks[i].actual_start, self.tasks[i].actual_finish) {
            let cal = self.task_calendar(&self.tasks[i]);
            self.tasks[i].actual_finish = Some(cal.add(s, d));
        }
        let t = &mut self.tasks[i];
        t.duration = d;
        t.milestone = d == 0;
        for a in t.assignments.iter_mut().filter(|a| kinds.get(&a.res).copied().unwrap_or(ResKind::Work) == ResKind::Work) {
            if t.task_type == TaskType::FixedWork && d > 0 && a.work > 0 { a.units = a.work as f64 / d as f64; }
            else { a.work = (d as f64 * a.units).round() as i64; }
        }
    }

    pub fn set_assignments(&mut self, i: usize, new: &[(u32, f64)]) {
        let kinds: HashMap<u32, ResKind> = self.resources.iter().map(|r| (r.uid, r.kind)).collect();
        let is_work = |u: u32| kinds.get(&u).copied().unwrap_or(ResKind::Work) == ResKind::Work;
        let t = &mut self.tasks[i];
        let (dur, old) = (t.duration, std::mem::take(&mut t.assignments));
        let old_total: i64 = old.iter().filter(|a| is_work(a.res)).map(|a| a.work).sum();
        let old_work_res: HashSet<u32> = old.iter().filter(|a| is_work(a.res)).map(|a| a.res).collect();
        let mut out: Vec<Assignment> = vec![];
        for &(r, u) in new {
            if out.iter().any(|a| a.res == r) { continue; }
            let work = if !is_work(r) { 0 } else {
                old.iter().find(|a| a.res == r && (a.units - u).abs() < 1e-9).map_or_else(|| (dur as f64 * u).round() as i64, |a| a.work)
            };
            out.push(Assignment { res: r, units: u, work });
        }
        let new_work_res: HashSet<u32> = out.iter().filter(|a| is_work(a.res)).map(|a| a.res).collect();
        let sum_units: f64 = out.iter().filter(|a| is_work(a.res)).map(|a| a.units).sum();
        if t.effort_driven && old_total > 0 && !old_work_res.is_empty() && new_work_res != old_work_res && sum_units > 0.0 {
            if t.task_type == TaskType::FixedDuration {
                for a in out.iter_mut().filter(|a| is_work(a.res)) {
                    a.work = (old_total as f64 * a.units / sum_units).round() as i64;
                    if dur > 0 { a.units = a.work as f64 / dur as f64; }
                }
            } else {
                let nd = (old_total as f64 / sum_units).round() as i64;
                t.duration = nd;
                for a in out.iter_mut().filter(|a| is_work(a.res)) { a.work = (nd as f64 * a.units).round() as i64; }
            }
        }
        t.assignments = out;
    }

    pub fn set_assignment_units(&mut self, i: usize, k: usize, units: f64) {
        let is_work = self.tasks[i].assignments.get(k).is_some_and(|a| self.res_kind(a.res) == ResKind::Work);
        let t = &mut self.tasks[i];
        let Some(a) = t.assignments.get_mut(k) else { return };
        a.units = units.max(0.0);
        if !is_work { return; }
        if t.task_type == TaskType::FixedDuration || a.work == 0 { a.work = (t.duration as f64 * a.units).round() as i64; }
        else { self.duration_from_work(i); }
    }

    pub fn set_assignment_work(&mut self, i: usize, k: usize, work: i64) {
        let t = &mut self.tasks[i];
        let Some(a) = t.assignments.get_mut(k) else { return };
        a.work = work.max(0);
        if t.task_type == TaskType::FixedDuration { if t.duration > 0 { a.units = a.work as f64 / t.duration as f64; } }
        else { self.duration_from_work(i); }
    }

    fn duration_from_work(&mut self, i: usize) {
        let kinds: HashMap<u32, ResKind> = self.resources.iter().map(|r| (r.uid, r.kind)).collect();
        let t = &mut self.tasks[i];
        if let Some(d) = t.assignments.iter()
            .filter(|a| kinds.get(&a.res).copied().unwrap_or(ResKind::Work) == ResKind::Work && a.units > 0.0)
            .map(|a| (a.work as f64 / a.units).round() as i64).max()
        {
            t.duration = d;
            t.milestone = d == 0;
        }
    }

    pub fn set_percent(&mut self, i: usize, pct: u8) {
        let t = &mut self.tasks[i];
        if t.summary { return; }
        t.percent = pct.min(100);
        if t.percent == 0 { t.actual_start = None; t.actual_finish = None; return; }
        if t.actual_start.is_none() { t.actual_start = Some(t.start); }
        t.actual_finish = if t.percent >= 100 { t.actual_finish.or(Some(t.finish)) } else { None };
    }

    pub fn set_actual_start(&mut self, i: usize, v: Option<NaiveDateTime>) {
        let t = &mut self.tasks[i];
        t.actual_start = v;
        if v.is_none() { t.actual_finish = None; t.percent = 0; }
    }

    pub fn set_actual_finish(&mut self, i: usize, v: Option<NaiveDateTime>) {
        match v {
            Some(f) => {
                let cal = self.task_calendar(&self.tasks[i]);
                let s = self.tasks[i].actual_start.unwrap_or(self.tasks[i].start).min(f);
                let d = cal.work_between(s, f).max(0);
                self.tasks[i].actual_start = Some(s);
                if !self.tasks[i].milestone || d > 0 { self.set_duration(i, d); }
                let t = &mut self.tasks[i];
                t.actual_finish = Some(f);
                t.percent = 100;
            }
            None => { let t = &mut self.tasks[i]; t.actual_finish = None; t.percent = t.percent.min(99); }
        }
    }

    pub fn set_start(&mut self, i: usize, dt: NaiveDateTime) {
        let t = &mut self.tasks[i];
        if t.mode == TaskMode::Manual { t.manual_start = Some(dt); } else { t.constraint_type = ConstraintType::Snet; t.constraint = Some(dt); }
    }

    pub fn set_constraint(&mut self, i: usize, kind: ConstraintType, date: Option<NaiveDateTime>) {
        let t = &mut self.tasks[i];
        t.constraint_type = kind;
        t.constraint = kind.needs_date().then_some(date).flatten();
    }

    pub fn schedule(&mut self) {
        let n = self.tasks.len();
        for i in 0..n {
            let summary = i + 1 < n && self.tasks[i + 1].level > self.tasks[i].level;
            let t = &mut self.tasks[i];
            t.summary = summary;
            if summary {
                t.own.get_or_insert(OwnValues { task_type: t.task_type, duration: t.duration, percent: t.percent });
                t.task_type = TaskType::FixedDuration;
            } else if let Some(o) = t.own.take() {
                (t.task_type, t.duration, t.percent) = (o.task_type, o.duration, o.percent);
            }
        }
        let mut plan = Plan::new(self);
        plan.run();
        let Plan { start, finish, ls, lf, slack, cycle, .. } = plan;
        self.cycle_warning = cycle;
        let proj_cal = self.calendar();
        for i in 0..n {
            let t = &mut self.tasks[i];
            (t.start, t.finish, t.late_start, t.late_finish) = (start[i], finish[i], ls[i], lf[i]);
            if t.summary { t.duration = proj_cal.work_between(start[i], finish[i]).max(0); }
            else { t.slack = slack[i]; t.critical = slack[i] <= 0 && t.percent < 100; }
        }
        for i in (0..n).rev() {
            if !self.tasks[i].summary { continue; }
            let (mut crit, mut sl, mut wd, mut wt, mut leaves, mut pct_sum) = (false, i64::MAX, 0.0, 0.0, 0.0, 0.0);
            for j in i + 1..self.subtree_end(i) {
                if !self.tasks[j].summary {
                    let c = &self.tasks[j];
                    crit |= c.critical;
                    sl = sl.min(c.slack);
                    let d = c.duration.max(0) as f64;
                    wt += d;
                    wd += d * c.percent as f64 / 100.0;
                    leaves += 1.0;
                    pct_sum += c.percent as f64;
                }
            }
            let t = &mut self.tasks[i];
            t.critical = crit;
            t.slack = if sl == i64::MAX { 0 } else { sl };
            t.percent = if wt > 0.0 { (wd / wt * 100.0).round() as u8 } else if leaves > 0.0 { (pct_sum / leaves).round() as u8 } else { 0 };
        }
        self.compute_overallocation();
    }

    fn compute_overallocation(&mut self) {
        for t in &mut self.tasks { t.overallocated = false; }
        let mut per_res: HashMap<u32, Vec<(NaiveDateTime, NaiveDateTime, f64, usize)>> = HashMap::new();
        for (i, t) in self.tasks.iter().enumerate().filter(|(_, t)| !t.summary && t.duration != 0 && t.finish > t.start) {
            for a in &t.assignments { per_res.entry(a.res).or_default().push((t.start, t.finish, a.units, i)); }
        }
        let (mut res_over, mut over_tasks) = (HashSet::new(), HashSet::new());
        for (r, v) in per_res {
            let Some(res) = self.res_by_uid(r).filter(|r| r.kind == ResKind::Work) else { continue };
            let mut events: Vec<_> = v.iter().flat_map(|&(s, f, u, i)| [(s, 1i32, u, i), (f, -1, u, i)]).collect();
            events.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut active: Vec<(usize, f64)> = vec![];
            for (_, d, u, i) in events {
                if d > 0 {
                    active.push((i, u));
                    if active.iter().map(|x| x.1).sum::<f64>() > res.max_units + 1e-6 {
                        res_over.insert(r);
                        over_tasks.extend(active.iter().map(|x| x.0));
                    }
                } else if let Some(p) = active.iter().position(|x| x.0 == i) { active.remove(p); }
            }
        }
        for r in &mut self.resources { r.overallocated = res_over.contains(&r.uid); }
        for i in over_tasks { self.tasks[i].overallocated = true; }
    }

    pub fn keep_file_starts(&mut self, file_starts: &HashMap<u32, NaiveDateTime>) {
        self.schedule();
        let mut changed = false;
        for t in &mut self.tasks {
            if t.summary || t.mode != TaskMode::Auto || t.actual_start.is_some() || t.constraint_kind() != ConstraintType::Asap { continue; }
            if let Some(&fs) = file_starts.get(&t.uid).filter(|&&fs| fs > t.start + Duration::minutes(1)) {
                (t.constraint_type, t.constraint, changed) = (ConstraintType::Snet, Some(fs), true);
            }
        }
        if changed { self.schedule(); }
    }

    pub fn set_baseline(&mut self) { for t in &mut self.tasks { t.baseline = Some((t.start, t.finish)); } }
    pub fn pred_text(&self, t: &Task) -> String { self.pred_text_by(t, |u| self.index_of_uid(u)) }
    pub fn pred_text_in(&self, t: &Task, rows: &HashMap<u32, usize>) -> String { self.pred_text_by(t, |u| rows.get(&u).copied()) }

    pub fn rows_by_uid(&self) -> HashMap<u32, usize> {
        let mut rows = HashMap::with_capacity(self.tasks.len());
        for (i, t) in self.tasks.iter().enumerate() { rows.entry(t.uid).or_insert(i); }
        rows
    }

    fn pred_text_by(&self, t: &Task, row_of: impl Fn(u32) -> Option<usize>) -> String {
        t.preds.iter().filter_map(|l| {
            let mut s = (row_of(l.pred)? + 1).to_string();
            if l.kind != LinkType::FS || l.lag != 0 { s.push_str(l.kind.label()); }
            s.push_str(&self.fmt_lag(l.lag));
            Some(s)
        }).collect::<Vec<_>>().join(",")
    }

    pub fn parse_preds(&self, ti: usize, text: &str) -> Result<Vec<Link>, String> {
        let out = self.parse_links(ti, text)?;
        let mut copy = self.clone();
        copy.tasks[ti].preds.clear();
        for l in &out {
            if copy.creates_cycle(l.pred, copy.tasks[ti].uid) {
                return Err("That link would create a loop (circular relationship) or link a task to its own summary".into());
            }
            copy.tasks[ti].preds.push(l.clone());
        }
        Ok(out)
    }

    pub fn parse_links(&self, ti: usize, text: &str) -> Result<Vec<Link>, String> {
        let mut out = vec![];
        let is_summary = ti + 1 < self.tasks.len() && self.tasks[ti + 1].level > self.tasks[ti].level;
        for p in text.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
            let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
            let id: usize = digits.parse().map_err(|_| format!("'{p}' is not a valid predecessor"))?;
            if id == 0 || id > self.tasks.len() { return Err(format!("There is no task with ID {id}")); }
            if id - 1 == ti { return Err("A task can't be linked to itself".into()); }
            let rest = p[digits.len()..].trim().to_uppercase();
            let (kind, rest) = LinkType::ALL.iter().find_map(|&k| rest.strip_prefix(k.label()).map(|r| (k, r))).unwrap_or((LinkType::FS, rest.as_str()));
            let rest = rest.trim();
            let lag = if rest.is_empty() { 0 } else {
                let v = self.parse_dur(rest.trim_start_matches(['+', '-'])).ok_or_else(|| format!("Can't read the lag '{rest}'"))?;
                if rest.starts_with('-') { -v } else { v }
            };
            if is_summary && matches!(kind, LinkType::FF | LinkType::SF) {
                return Err("A summary task can't have a finish-to-finish or start-to-finish predecessor".into());
            }
            out.push(Link { pred: self.tasks[id - 1].uid, kind, lag });
        }
        Ok(out)
    }

    pub fn resource_names(&self, t: &Task) -> String {
        t.assignments.iter().filter_map(|a| {
            let r = self.res_by_uid(a.res)?;
            Some(match r.kind {
                ResKind::Material => format!("{}[{}]", r.name, fmt_num(a.units)),
                ResKind::Work if (a.units - 1.0).abs() > 1e-9 => format!("{}[{}]", r.name, fmt_units(a.units)),
                _ => r.name.clone(),
            })
        }).collect::<Vec<_>>().join(", ")
    }

    pub fn set_resource_names(&mut self, ti: usize, text: &str) {
        let mut pairs: Vec<(u32, f64)> = vec![];
        for part in text.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
            let (name, units) = match part.find('[') {
                Some(b) => {
                    let v = part[b + 1..].trim_end_matches(']').trim().trim_end_matches('%').trim().replace(',', ".").parse::<f64>().ok();
                    (part[..b].trim(), v)
                }
                None => (part, None),
            };
            if name.is_empty() { continue; }
            let uid = if let Some(r) = self.resources.iter().find(|r| r.name.eq_ignore_ascii_case(name)) { r.uid } else {
                let uid = self.alloc_res_uid();
                self.resources.push(Resource::new(uid, name));
                self.ensure_resource_calendar(uid);
                uid
            };
            let u = match (units, self.res_kind(uid)) {
                (Some(v), ResKind::Material) => v,
                (Some(v), _) => v / 100.0,
                (None, _) => self.tasks[ti].assignments.iter().find(|a| a.res == uid).map_or(1.0, |a| a.units),
            };
            if !pairs.iter().any(|p| p.0 == uid) { pairs.push((uid, u)); }
        }
        self.set_assignments(ti, &pairs);
    }

    pub fn delete_rows(&mut self, rows: &[usize]) {
        let mut remove = HashSet::new();
        for &r in rows { if r < self.tasks.len() { remove.extend(r..self.subtree_end(r)); } }
        let removed_uids: HashSet<u32> = remove.iter().map(|&i| self.tasks[i].uid).collect();
        let mut i = 0;
        self.tasks.retain(|_| { i += 1; !remove.contains(&(i - 1)) });
        for t in &mut self.tasks { t.preds.retain(|l| !removed_uids.contains(&l.pred)); }
        self.normalize_levels();
    }

    pub fn delete_resource(&mut self, row: usize) {
        if row >= self.resources.len() { return; }
        let r = self.resources.remove(row);
        for t in &mut self.tasks { t.assignments.retain(|a| a.res != r.uid); }
        if let Some(c) = r.calendar {
            let used = self.calendar_uid == c || self.resources.iter().any(|x| x.calendar == Some(c))
                || self.tasks.iter().any(|t| t.calendar == Some(c)) || self.calendars.iter().any(|x| x.base == Some(c));
            if !used && !self.calendar_by_uid(c).is_some_and(WorkCalendar::is_base) { self.calendars.retain(|x| x.uid != c); }
        }
    }

    pub fn sample(today: NaiveDate) -> Self {
        let mut start = today - Duration::days(14);
        while start.weekday() != Weekday::Mon { start -= Duration::days(1); }
        let mut p = Self::new_blank(start);
        (p.name, p.manager) = ("Office Relocation".into(), "Project Manager".into());
        for (n, g, rate) in [
            ("Alex Morgan", "Management", 65.0), ("Sam Rivera", "Facilities", 45.0),
            ("Jordan Lee", "IT", 55.0), ("Taylor Kim", "IT", 50.0), ("Moving Crew", "Vendors", 80.0),
        ] {
            let uid = p.alloc_res_uid();
            p.resources.push(Resource { group: g.into(), rate, ..Resource::new(uid, n) });
        }
        use LinkType::{FS, SS};
        let rows: &[(u32, &str, f64, &[(usize, LinkType, f64)], &[u32], u8)] = &[
            (1, "Planning", 0.0, &[], &[], 0),
            (2, "Define requirements", 3.0, &[], &[1], 100),
            (2, "Select new location", 5.0, &[(2, FS, 0.0)], &[1, 2], 100),
            (2, "Sign lease", 0.0, &[(3, FS, 0.0)], &[1], 100),
            (1, "Preparation", 0.0, &[], &[], 0),
            (2, "Floor plan and seating", 4.0, &[(4, FS, 0.0)], &[2], 60),
            (2, "Order furniture", 2.0, &[(6, SS, 2.0)], &[2], 20),
            (2, "Network design", 5.0, &[(4, FS, 0.0)], &[3], 40),
            (2, "Order network equipment", 2.0, &[(8, FS, 0.0)], &[4], 0),
            (2, "Hire moving company", 3.0, &[(4, FS, 1.0)], &[1], 30),
            (1, "Moving", 0.0, &[], &[], 0),
            (2, "Install network and phones", 4.0, &[(9, FS, 2.0)], &[3, 4], 0),
            (2, "Furniture delivery", 2.0, &[(7, FS, 5.0)], &[5], 0),
            (2, "Pack offices", 3.0, &[(10, FS, 0.0)], &[2, 5], 0),
            (2, "Moving weekend", 2.0, &[(12, FS, 0.0), (13, FS, 0.0), (14, FS, 0.0)], &[5], 0),
            (1, "Wrap-up", 0.0, &[], &[], 0),
            (2, "Unpack and set up desks", 3.0, &[(15, FS, 0.0)], &[2, 3], 0),
            (2, "Post-move IT check", 2.0, &[(17, SS, 1.0)], &[4], 0),
            (2, "Return old keys", 1.0, &[(15, FS, 0.0)], &[1], 0),
            (2, "Move complete", 0.0, &[(17, FS, 0.0), (18, FS, 0.0), (19, FS, 0.0)], &[], 0),
        ];
        for &(lvl, name, days, _, res, _) in rows {
            let (uid, dur) = (p.alloc_uid(), (days * DAY_MIN as f64) as i64);
            let mut t = Task::new(uid, name, dur);
            t.level = lvl;
            t.assignments = res.iter().map(|&r| Assignment::new(r, 1.0, dur)).collect();
            p.tasks.push(t);
        }
        for (i, &(_, _, _, preds, _, _)) in rows.iter().enumerate() {
            for &(id, kind, lag) in preds {
                let pred = p.tasks[id - 1].uid;
                p.tasks[i].preds.push(Link { pred, kind, lag: (lag * DAY_MIN as f64) as i64 });
            }
        }
        p.tasks[5].notes = "Confirm seating with each team lead before ordering furniture.".into();
        p.tasks[19].deadline = Some((start + Duration::days(45)).and_hms_opt(17, 0, 0).unwrap());
        p.schedule();
        for (i, &(_, _, _, _, _, pct)) in rows.iter().enumerate() { if pct > 0 { p.set_percent(i, pct); } }
        p.schedule();
        p.set_baseline();
        p.set_duration(7, 6 * DAY_MIN);
        p.schedule();
        p
    }
}

#[derive(Clone, Debug)]
pub struct TaskClip {
    pub tasks: Vec<Task>,
    pub resources: Vec<Resource>,
    pub linked: HashMap<u32, String>,
    pub custom_fields: Vec<CustomField>,
    pub calendars: HashMap<u32, String>,
}

impl TaskClip {
    pub fn is_empty(&self) -> bool { self.tasks.is_empty() }
    pub fn roots(&self) -> Vec<usize> {
        let (mut out, mut i) = (vec![], 0);
        while i < self.tasks.len() { out.push(i); i = subtree_end_in(&self.tasks, i); }
        out
    }
}

impl Project {
    pub fn copy_rows(&self, rows: &[usize]) -> TaskClip {
        let (mut tasks, mut used) = (vec![], HashSet::new());
        for r in self.selection_roots(rows) {
            let base = self.tasks[r].level;
            for t in &self.tasks[r..self.subtree_end(r)] {
                let mut t = t.clone();
                t.level = t.level - base + 1;
                used.extend(t.assignments.iter().map(|a| a.res));
                tasks.push(t);
            }
        }
        let resources = self.resources.iter().filter(|r| used.contains(&r.uid)).cloned().collect();
        let copied: HashSet<u32> = tasks.iter().map(|t| t.uid).collect();
        let mut linked = HashMap::new();
        for l in tasks.iter().flat_map(|t| &t.preds).filter(|l| !copied.contains(&l.pred)) {
            if let Some(p) = self.index_of_uid(l.pred) { linked.entry(l.pred).or_insert_with(|| self.tasks[p].name.clone()); }
        }
        let calendars = tasks.iter().filter_map(|t| t.calendar).filter_map(|c| self.calendar_by_uid(c).map(|cal| (c, cal.name.clone()))).collect();
        TaskClip { tasks, resources, linked, custom_fields: self.custom_fields.clone(), calendars }
    }

    pub fn paste_rows(&mut self, clip: &TaskClip, at: usize, level: u32) -> Vec<usize> {
        if clip.is_empty() { return vec![]; }
        let (at, shift, first) = (at.min(self.tasks.len()), level.max(1) as i64 - 1, self.alloc_uid());
        let new_uids: HashMap<u32, u32> = clip.tasks.iter().enumerate().map(|(k, t)| (t.uid, first + k as u32)).collect();
        self.next_uid = first + clip.tasks.len() as u32;
        let mut res_uids = HashMap::new();
        for r in &clip.resources {
            let uid = self.resources.iter().find(|x| x.name.eq_ignore_ascii_case(&r.name)).map(|x| x.uid).unwrap_or_else(|| {
                let uid = self.alloc_res_uid();
                self.resources.push(Resource { uid, calendar: None, overallocated: false, ..r.clone() });
                uid
            });
            res_uids.insert(r.uid, uid);
        }
        let field_map: Vec<Option<usize>> = clip.custom_fields.iter().map(|f| {
            self.custom_fields.iter().position(|d| d.name.eq_ignore_ascii_case(&f.name))
                .or_else(|| self.custom_fields.iter().position(|d| d.field.eq_ignore_ascii_case(&f.field)))
        }).collect();
        let mut pasted: Vec<Task> = clip.tasks.iter().map(|t| {
            let mut t = t.clone();
            t.uid = new_uids[&t.uid];
            t.level = (t.level as i64 + shift).max(1) as u32;
            t.assignments = t.assignments.iter().filter_map(|a| res_uids.get(&a.res).map(|&res| Assignment { res, ..*a })).collect();
            let mut custom = vec![String::new(); self.custom_fields.len()];
            for (k, v) in t.custom.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
                if let Some(Some(d)) = field_map.get(k) { custom[*d] = v.clone(); }
            }
            t.custom = custom;
            t.calendar = t.calendar.and_then(|c| clip.calendars.get(&c))
                .and_then(|name| self.calendars.iter().find(|x| x.name.eq_ignore_ascii_case(name)).map(|x| x.uid));
            t
        }).collect();
        let (rows, mut outside) = (self.rows_by_uid(), vec![]);
        for (k, t) in pasted.iter_mut().enumerate() {
            let mut preds = Vec::with_capacity(t.preds.len());
            for l in &t.preds {
                if let Some(&p) = new_uids.get(&l.pred) {
                    if p != t.uid { preds.push(Link { pred: p, ..*l }); }
                } else if clip.linked.get(&l.pred).is_some_and(|n| rows.get(&l.pred).is_some_and(|&j| &self.tasks[j].name == n)) {
                    outside.push((at + k, preds.len(), l.clone()));
                }
            }
            t.preds = preds;
        }
        self.tasks.splice(at..at, pasted);
        self.normalize_levels();
        let mut added = (usize::MAX, 0);
        for (row, pos, l) in outside {
            if added.0 != row { added = (row, 0); }
            if !self.creates_cycle(l.pred, self.tasks[row].uid) { self.tasks[row].preds.insert(pos + added.1, l); added.1 += 1; }
        }
        clip.roots().into_iter().map(|k| at + k).collect()
    }
}

fn strong_components(n: usize, out: &[Vec<usize>], links: &[(usize, usize)]) -> Vec<usize> {
    const NONE: usize = usize::MAX;
    let (mut index, mut low, mut on_stack, mut comp) = (vec![NONE; n], vec![0; n], vec![false; n], vec![NONE; n]);
    let (mut stack, mut call, mut next_idx, mut next_comp) = (vec![], vec![], 0, 0);
    for root in 0..n {
        if index[root] != NONE { continue; }
        call.push((root, 0));
        (index[root], low[root], on_stack[root]) = (next_idx, next_idx, true);
        next_idx += 1;
        stack.push(root);
        while let Some(&(v, pos)) = call.last() {
            if let Some(&e) = out[v].get(pos) {
                call.last_mut().unwrap().1 += 1;
                let w = links[e].1;
                if index[w] == NONE {
                    (index[w], low[w], on_stack[w]) = (next_idx, next_idx, true);
                    next_idx += 1;
                    stack.push(w);
                    call.push((w, 0));
                } else if on_stack[w] { low[v] = low[v].min(index[w]); }
                continue;
            }
            call.pop();
            if let Some(&(u, _)) = call.last() { low[u] = low[u].min(low[v]); }
            if low[v] == index[v] {
                while let Some(w) = stack.pop() {
                    (on_stack[w], comp[w]) = (false, next_comp);
                    if w == v { break; }
                }
                next_comp += 1;
            }
        }
    }
    comp
}

struct Plan<'a> {
    p: &'a Project,
    pool: Vec<Cal>,
    sets: Vec<Vec<usize>>,
    own: Vec<usize>,
    eff: Vec<Vec<(usize, LinkType, i64)>>,
    floor: Vec<Option<NaiveDateTime>>,
    parents: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
    order: Vec<usize>,
    cycle: bool,
    proj_start: NaiveDateTime,
    alap: Vec<Option<NaiveDateTime>>,
    start: Vec<NaiveDateTime>,
    finish: Vec<NaiveDateTime>,
    ls: Vec<NaiveDateTime>,
    lf: Vec<NaiveDateTime>,
    slack: Vec<i64>,
}

impl<'a> Plan<'a> {
    fn new(p: &'a Project) -> Self {
        let (n, parents, uid_idx) = (p.tasks.len(), p.parents(), p.rows_by_uid());
        let cal_exists = |u: u32| p.calendars.iter().any(|c| c.uid == u);
        let (mut pool, mut key_idx) = (vec![p.calendar()], HashMap::from([((None, None), 0usize)]));
        let mut get_cal = |tc: Option<u32>, rc: Option<u32>, pool: &mut Vec<Cal>| -> usize {
            if let Some(&k) = key_idx.get(&(tc, rc)) { return k; }
            let c = p.calendar_for(tc, rc);
            let k = pool.iter().position(|x| *x == c).unwrap_or_else(|| { pool.push(c); pool.len() - 1 });
            key_idx.insert((tc, rc), k);
            k
        };
        let (mut sets, mut own) = (vec![vec![]; n], vec![0; n]);
        for (i, t) in p.tasks.iter().enumerate() {
            let tc = t.calendar.filter(|u| cal_exists(*u));
            own[i] = get_cal(tc, None, &mut pool);
            let rcs: Vec<Option<u32>> = t.assignments.iter().filter_map(|a| p.res_by_uid(a.res))
                .filter(|r| r.kind == ResKind::Work).map(|r| r.calendar.filter(|u| cal_exists(*u))).collect();
            if rcs.is_empty() || (tc.is_some() && t.ignore_resource_calendar) {
                sets[i].push(own[i]);
            } else {
                for rc in rcs {
                    let k = get_cal(tc, rc.or(Some(p.calendar_uid)), &mut pool);
                    if !sets[i].contains(&k) { sets[i].push(k); }
                }
            }
        }
        let (mut eff, mut floor, mut children) = (vec![vec![]; n], vec![None; n], vec![vec![]; n]);
        for i in 0..n {
            if let Some(par) = parents[i] { children[par].push(i); }
            if p.tasks[i].summary { continue; }
            let mut j = Some(i);
            while let Some(k) = j {
                for l in &p.tasks[k].preds {
                    if k != i && matches!(l.kind, LinkType::FF | LinkType::SF) { continue; }
                    if let Some(&pi) = uid_idx.get(&l.pred) { eff[i].push((pi, l.kind, l.lag)); }
                }
                if k != i {
                    let st = &p.tasks[k];
                    if let (ConstraintType::Snet | ConstraintType::Mso, Some(c)) = (st.constraint_kind(), st.constraint) {
                        floor[i] = Some(floor[i].map_or(c, |f: NaiveDateTime| f.max(c)));
                    }
                }
                j = parents[k];
            }
        }
        let (mut indeg, mut out_edges) = (vec![0usize; n], vec![vec![]; n]);
        for i in 0..n {
            for &(pi, _, _) in &eff[i] { out_edges[pi].push(i); indeg[i] += 1; }
            for &c in &children[i] { out_edges[c].push(i); indeg[i] += 1; }
        }
        let mut q: VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(i) = q.pop_front() {
            order.push(i);
            for &j in &out_edges[i] { indeg[j] -= 1; if indeg[j] == 0 { q.push_back(j); } }
        }
        let cycle = order.len() < n;
        if cycle {
            let placed: HashSet<usize> = order.iter().copied().collect();
            order.extend((0..n).filter(|i| !placed.contains(i)));
        }
        let proj_start = pool[0].next_start(p.start.and_hms_opt(0, 0, 0).unwrap());
        Self {
            p, pool, sets, own, eff, floor, parents, children, order, cycle, proj_start,
            alap: vec![None; n], start: vec![proj_start; n], finish: vec![proj_start; n],
            ls: vec![proj_start; n], lf: vec![proj_start; n], slack: vec![0; n],
        }
    }

    fn align_start(&self, i: usize, cand: NaiveDateTime, dur: i64) -> NaiveDateTime {
        if dur == 0 && self.pool[self.own[i]].is_period_end(cand) { return cand; }
        self.sets[i].iter().map(|&k| self.pool[k].next_start(cand)).min().unwrap_or(cand)
    }
    fn finish_of(&self, i: usize, start: NaiveDateTime, dur: i64) -> NaiveDateTime {
        if dur <= 0 { start } else { self.sets[i].iter().map(|&k| self.pool[k].add(self.pool[k].next_start(start), dur)).max().unwrap_or(start) }
    }
    fn start_of(&self, i: usize, finish: NaiveDateTime, dur: i64) -> NaiveDateTime {
        if dur <= 0 { finish } else { self.sets[i].iter().map(|&k| self.pool[k].sub(self.pool[k].prev_end(finish), dur)).min().unwrap_or(finish) }
    }
    fn align_finish(&self, i: usize, cand: NaiveDateTime, dur: i64) -> NaiveDateTime {
        if dur == 0 { cand } else { self.sets[i].iter().map(|&k| self.pool[k].prev_end(cand)).max().unwrap_or(cand) }
    }

    fn forward_leaf(&mut self, i: usize) {
        let (t, dur) = (&self.p.tasks[i], self.p.tasks[i].duration.max(0));
        if let Some(a) = t.actual_start {
            (self.start[i], self.finish[i]) = (a, t.actual_finish.unwrap_or_else(|| self.finish_of(i, a, dur)).max(a));
            return;
        }
        if t.mode == TaskMode::Manual {
            let s = t.manual_start.unwrap_or(self.proj_start);
            (self.start[i], self.finish[i]) = (s, self.finish_of(i, s, dur));
            return;
        }
        let lc = &self.pool[self.own[i]];
        let mut cand = self.floor[i].map_or(self.proj_start, |f| self.proj_start.max(f));
        for &(p, kind, lag) in &self.eff[i] {
            cand = cand.max(match kind {
                LinkType::FS => lc.add(self.finish[p], lag),
                LinkType::SS => lc.add(self.start[p], lag),
                LinkType::FF => self.start_of(i, lc.add(self.finish[p], lag), dur),
                LinkType::SF => self.start_of(i, lc.add(self.start[p], lag), dur),
            });
        }
        if let Some(c) = t.constraint {
            match t.constraint_kind() {
                ConstraintType::Snet => cand = cand.max(c),
                ConstraintType::Fnet => cand = cand.max(self.start_of(i, c, dur)),
                ConstraintType::Mso => cand = c,
                ConstraintType::Mfo => cand = self.start_of(i, c, dur),
                ConstraintType::Snlt => cand = cand.min(c),
                ConstraintType::Fnlt => cand = cand.min(self.start_of(i, c, dur)),
                ConstraintType::Asap | ConstraintType::Alap => {}
            }
        }
        if let Some(a) = self.alap[i] { cand = cand.max(a); }
        let s = self.align_start(i, cand, dur);
        (self.start[i], self.finish[i]) = (s, self.finish_of(i, s, dur));
    }

    fn forward(&mut self) {
        for _ in 0..if self.cycle { 4 } else { 1 } {
            for k in 0..self.order.len() {
                let i = self.order[k];
                if self.p.tasks[i].summary {
                    let ch = &self.children[i];
                    if let (Some(s), Some(f)) = (ch.iter().map(|&c| self.start[c]).min(), ch.iter().map(|&c| self.finish[c]).max()) {
                        (self.start[i], self.finish[i]) = (s, f);
                    }
                } else { self.forward_leaf(i); }
            }
        }
    }

    fn backward(&mut self) {
        let n = self.p.tasks.len();
        let pf = (0..n).map(|i| self.finish[i]).max().unwrap_or(self.proj_start);
        let mut succ = vec![vec![]; n];
        for s in 0..n { for &(p, kind, lag) in &self.eff[s] { succ[p].push((s, kind, lag)); } }
        let (mut sum_lf, mut sum_ls) = (vec![None; n], vec![None; n]);
        let opt_min = |a: Option<NaiveDateTime>, b: NaiveDateTime| Some(a.map_or(b, |a| a.min(b)));
        for k in (0..self.order.len()).rev() {
            let (i, t, parent) = (self.order[k], &self.p.tasks[self.order[k]], self.parents[self.order[k]]);
            if t.summary {
                let mut f = parent.and_then(|q| sum_lf[q]);
                let mut st = parent.filter(|&q| self.start[q] == self.start[i]).and_then(|q| sum_ls[q]);
                for &(s, kind, lag) in &succ[i] {
                    let lc = &self.pool[self.own[s]];
                    match kind {
                        LinkType::FS => f = opt_min(f, lc.add(self.ls[s], -lag)),
                        LinkType::FF => f = opt_min(f, lc.add(self.lf[s], -lag)),
                        LinkType::SS => st = opt_min(st, lc.add(self.ls[s], -lag)),
                        LinkType::SF => st = opt_min(st, lc.add(self.lf[s], -lag)),
                    }
                }
                (sum_lf[i], sum_ls[i]) = (f, st);
                continue;
            }
            let (dur, mut lf) = (t.duration.max(0), pf);
            for &(s, kind, lag) in &succ[i] {
                let lc = &self.pool[self.own[s]];
                lf = lf.min(match kind {
                    LinkType::FS => lc.add(self.ls[s], -lag),
                    LinkType::SS => self.finish_of(i, lc.add(self.ls[s], -lag), dur),
                    LinkType::FF => lc.add(self.lf[s], -lag),
                    LinkType::SF => self.finish_of(i, lc.add(self.lf[s], -lag), dur),
                });
            }
            if let Some(q) = parent {
                if let Some(f) = sum_lf[q] { lf = lf.min(f); }
                if let (Some(st), true) = (sum_ls[q], self.start[q] == self.start[i]) { lf = lf.min(self.finish_of(i, st, dur)); }
            }
            match (t.constraint_kind(), t.constraint) {
                (ConstraintType::Mso | ConstraintType::Mfo, Some(_)) => lf = lf.min(self.finish[i]),
                (ConstraintType::Snlt, Some(c)) => lf = lf.min(self.finish_of(i, c, dur)),
                (ConstraintType::Fnlt, Some(c)) => lf = lf.min(c),
                _ => {}
            }
            if let Some(d) = t.deadline { lf = lf.min(d); }
            if t.actual_finish.is_some() { lf = self.finish[i]; }
            let lf = self.align_finish(i, lf, dur);
            (self.lf[i], self.ls[i]) = (lf, self.start_of(i, lf, dur));
            self.slack[i] = self.pool[self.sets[i][0]].work_between(self.finish[i], lf);
        }
        for k in 0..self.order.len() {
            let i = self.order[k];
            if self.p.tasks[i].summary {
                let ch = &self.children[i];
                if let (Some(s), Some(f)) = (ch.iter().map(|&c| self.ls[c]).min(), ch.iter().map(|&c| self.lf[c]).max()) {
                    (self.ls[i], self.lf[i]) = (s, f);
                }
            }
        }
    }

    fn run(&mut self) {
        self.forward();
        self.backward();
        let alap: Vec<usize> = (0..self.p.tasks.len()).filter(|&i| {
            let t = &self.p.tasks[i];
            !t.summary && t.mode == TaskMode::Auto && t.actual_start.is_none() && t.constraint_kind() == ConstraintType::Alap
        }).collect();
        if !alap.is_empty() {
            for &i in &alap { self.alap[i] = Some(self.ls[i]); }
            self.forward();
            self.backward();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate { NaiveDate::from_ymd_opt(y, m, day).unwrap() }
    fn dt(y: i32, m: u32, day: u32, h: u32) -> NaiveDateTime { d(y, m, day).and_hms_opt(h, 0, 0).unwrap() }

    fn outline(rows: &[(&str, u32, i64)]) -> Project {
        let mut p = Project::new_blank(d(2026, 12, 7));
        for &(name, level, days) in rows {
            let uid = p.alloc_uid();
            p.tasks.push(Task { level, ..Task::new(uid, name, days * DAY_MIN) });
        }
        p
    }

    fn chain() -> Project {
        let mut p = outline(&[("A", 1, 2), ("B", 1, 3)]);
        p.tasks[1].preds.push(Link { pred: 1, kind: LinkType::FS, lag: 0 });
        p.schedule();
        p
    }

    #[test]
    fn a_plan_with_numbers_out_of_range_opens_and_works() {
        let mut p = chain();
        (p.minutes_per_day, p.minutes_per_week, p.days_per_month) = (i64::MAX / 3, -5, 1000);
        p.tasks[0].uid = u32::MAX;
        p.tasks[1].preds[0] = Link { pred: u32::MAX, kind: LinkType::FS, lag: i64::MIN };
        let uid = p.alloc_res_uid();
        (p.tasks[1].duration, p.next_uid, p.next_res_uid) = (i64::MAX, u32::MAX, u32::MAX);
        p.resources.push(Resource { uid: u32::MAX - 1, rate: 1e300, ..Resource::new(uid, "Sam") });
        p.tasks[0].assignments.push(Assignment::new(u32::MAX - 1, 1.0, i64::MIN));
        let mut p: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        p.after_load();
        assert_eq!((p.minutes_per_day, p.minutes_per_week, p.days_per_month), (DAY_MIN, DAY_MIN * 5, 20));
        let a = p.tasks[0].uid;
        assert!(a <= UID_LIMIT && p.tasks[1].preds[0].pred == a);
        assert!(p.resources[0].uid <= UID_LIMIT && p.tasks[0].assignments[0].res == p.resources[0].uid);
        let goal = crate::recovery::default_goal(&p);
        let _ = crate::diff::plan_merge(None, &p, &chain());
        let mut other = p.clone();
        other.tasks[0].name = "Changed".into();
        let _ = crate::diff::plan_merge(Some(&p), &p, &other);
        let _ = crate::mpx::write_mpx_bytes(&p);
        let _ = crate::recovery::find(&p, &goal);
        let u = p.alloc_uid();
        assert!(u > p.tasks.iter().map(|t| t.uid).max().unwrap() && u <= UID_LIMIT + 1);
    }

    #[test]
    fn links_and_slack() {
        let mut p = chain();
        assert_eq!((p.tasks[0].start, p.tasks[0].finish), (dt(2026, 12, 7, 8), dt(2026, 12, 8, 17)));
        assert_eq!((p.tasks[1].start, p.tasks[1].finish), (dt(2026, 12, 9, 8), dt(2026, 12, 11, 17)));
        assert!(p.tasks[0].critical && p.tasks[1].critical);
        p.tasks[1].preds[0].lag = -DAY_MIN;
        p.schedule();
        assert_eq!(p.tasks[1].start, dt(2026, 12, 8, 8));
        p.tasks[1].preds[0] = Link { pred: 1, kind: LinkType::SS, lag: DAY_MIN };
        p.schedule();
        assert_eq!((p.tasks[1].start, p.tasks[0].slack), (dt(2026, 12, 8, 8), 0));
    }

    #[test]
    fn calendars_shape_the_dates() {
        let mut p = chain();
        p.calendars[0].exceptions.push(CalException { name: "Off".into(), from: d(2026, 12, 9), to: d(2026, 12, 9), periods: vec![] });
        p.schedule();
        assert_eq!((p.tasks[1].start, p.tasks[1].finish), (dt(2026, 12, 10, 8), dt(2026, 12, 14, 17)));
        let r = p.alloc_res_uid();
        p.resources.push(Resource::new(r, "Ana"));
        let c = p.ensure_resource_calendar(r).unwrap();
        let cal = p.calendars.iter_mut().find(|x| x.uid == c).unwrap();
        for wd in 1..=5 { cal.week[wd] = Some(vec![(480, 720)]); }
        p.set_assignments(0, &[(r, 1.0)]);
        p.schedule();
        assert_eq!(p.tasks[0].finish, dt(2026, 12, 11, 12));
        let uid = p.alloc_cal_uid();
        p.calendars.push(WorkCalendar { name: "24 Hours".into(), week: std::array::from_fn(|_| Some(vec![(0, 1440)])), ..WorkCalendar::standard(uid) });
        (p.tasks[0].calendar, p.tasks[0].ignore_resource_calendar) = (Some(uid), true);
        p.schedule();
        assert_eq!(p.tasks[0].finish, dt(2026, 12, 8, 0));
    }

    #[test]
    fn typed_dates_and_lengths() {
        for (s, want) in [
            ("my résumé", None), ("mar. 15 dé", None), ("2026-11-30 outage report", None),
            ("2026-11-30T08:00:00", Some(d(2026, 11, 30))),
        ] { assert_eq!(parse_date(s), want); }
        let p = chain();
        assert_eq!((p.parse_dur("30dk"), p.parse_dur("2 hafta")), (Some(30), Some(2 * p.minutes_per_week)));
        assert!(!fmt_lag_in(90, 0, 2400).is_empty());
    }

    #[test]
    fn a_loop_through_a_summary_is_refused() {
        let mut p = outline(&[("Phase", 1, 1), ("A", 2, 1), ("B", 2, 1), ("Review", 1, 1)]);
        p.tasks[3].preds.push(Link { pred: 1, kind: LinkType::FS, lag: 0 });
        p.normalize_levels();
        p.schedule();
        assert!(p.creates_cycle(4, 2) && !p.creates_cycle(2, 3));
    }

    #[test]
    fn dropping_loops_keeps_the_links_checking_each_one_would() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
        let mut dropped = 0;
        for round in 0..400 {
            let n = 2 + rnd(14) as usize;
            let mut p = Project::new_blank(d(2026, 12, 7));
            for i in 0..n {
                let uid = if i > 0 && rnd(20) == 0 { p.tasks[rnd(i as u64) as usize].uid } else { p.alloc_uid() };
                p.tasks.push(Task { level: 1 + rnd(3) as u32, ..Task::new(uid, "t", DAY_MIN) });
            }
            p.normalize_levels();
            let uids: Vec<u32> = p.tasks.iter().map(|t| t.uid).collect();
            for _ in 0..rnd(3 * n as u64) {
                let (s, pred) = (rnd(n as u64) as usize, if rnd(25) == 0 { 999 } else { uids[rnd(n as u64) as usize] });
                p.tasks[s].preds.push(Link { pred, kind: LinkType::FS, lag: 0 });
            }
            let mut want = p.clone();
            for k in 0..want.tasks.len() {
                for l in std::mem::take(&mut want.tasks[k].preds) {
                    if !want.creates_direct_cycle(l.pred, want.tasks[k].uid) { want.tasks[k].preds.push(l); }
                }
            }
            let before: usize = p.tasks.iter().map(|t| t.preds.len()).sum();
            p.drop_direct_cycles();
            for (a, b) in p.tasks.iter().zip(&want.tasks) { assert_eq!(a.preds, b.preds, "round {round}"); }
            dropped += before - p.tasks.iter().map(|t| t.preds.len()).sum::<usize>();
        }
        assert!(dropped > 500, "the plans had loops to drop ({dropped})");
    }

    #[test]
    fn predecessor_text_for_a_list_matches_one_at_a_time() {
        let mut p = chain();
        p.tasks.push(Task { preds: vec![Link { pred: 2, kind: LinkType::SS, lag: DAY_MIN }], ..Task::new(1, "A again", DAY_MIN) });
        p.tasks[1].preds.push(Link { pred: 42, kind: LinkType::FS, lag: 0 });
        let rows = p.rows_by_uid();
        assert_eq!(rows[&1], 0);
        for t in &p.tasks { assert_eq!(p.pred_text_in(t, &rows), p.pred_text(t)); }
        assert_eq!(p.pred_text(&p.tasks[1]), "1");
    }

    #[test]
    fn far_off_dates_from_a_damaged_file_are_dropped() {
        let mut p = chain();
        p.calendars[0].exceptions.push(CalException { name: "x".into(), from: NaiveDate::MAX, to: NaiveDate::MAX, periods: vec![] });
        p.tasks[0].deadline = NaiveDate::MAX.and_hms_opt(0, 0, 0);
        p.after_load();
        assert!(p.calendars[0].exceptions.is_empty() && p.tasks[0].deadline.is_none());
    }

    #[test]
    fn custom_input_follows_the_column_kind() {
        let mut p = Project::sample(d(2026, 3, 2));
        p.custom_fields = ["Number1", "Cost1", "Start1", "Finish1", "Duration1", "Flag1"].into_iter()
            .map(|n| CustomField { name: n.into(), field: n.into(), field_id: 0x0B40_0000 + task_field_id(n).unwrap() as u32, numeric: false }).collect();
        for (k, inp, want) in [
            (0, "12,5", "12.5"), (1, "$1,200", "1200"), (2, "2026-03-04", "2026-03-04 08:00"),
            (3, "2026-03-04", "2026-03-04 17:00"), (4, "2d", "2 days"), (4, "45m", "0.75 hrs"),
            (4, "7m", "7 mins"), (5, "x", FLAG_YES), (5, "no", ""),
        ] { assert_eq!(p.custom_input(k, inp).unwrap(), want); }
        for k in 0..6 {
            assert_eq!(p.custom_input(k, "  ").unwrap(), "");
            assert!(p.custom_input(k, "banana").is_err(), "column {k}");
        }
    }

    #[test]
    fn dates_with_odd_text_or_short_years() {
        assert_eq!(parse_datetime("Tür öffnen"), None);
        assert_eq!(parse_datetime("TBD – next sprint"), None);
        assert_eq!(parse_datetime("2026-12-07T08:00:00"), Some((d(2026, 12, 7), chrono::NaiveTime::from_hms_opt(8, 0, 0))));
        for (s, want) in [
            ("12/5/25", d(2025, 12, 5)), ("5 Dec 25", d(2025, 12, 5)), ("Dec 5 25", d(2025, 12, 5)),
            ("31.12.99", d(1999, 12, 31)), ("5 Dec 2025", d(2025, 12, 5)), ("12/05/2025", d(2025, 12, 5)), ("Fri 05 Dec 1975", d(1975, 12, 5)),
        ] { assert_eq!(parse_date(s), Some(want)); }
    }

    #[test]
    fn huge_lengths_do_not_overflow() {
        assert!(!fmt_custom_duration(i64::MAX, DAY_MIN).is_empty() && duration_unit(i64::MAX, DAY_MIN) == 3);
        assert!(!fmt_lag_in(i64::MIN, DAY_MIN, 5 * DAY_MIN).is_empty());
        assert!(!fmt_custom_duration(chain().parse_dur("99999999999999999999d").unwrap(), DAY_MIN).is_empty());
    }

    #[test]
    fn a_start_link_from_a_summary_holds_only_the_subtasks_it_starts_with() {
        let mut p = outline(&[("Phase", 1, 0), ("A", 2, 2), ("B", 2, 2), ("C", 1, 10)]);
        p.tasks[2].preds.push(Link { pred: 2, kind: LinkType::FS, lag: 0 });
        p.tasks[3].preds.push(Link { pred: 1, kind: LinkType::SS, lag: 0 });
        p.schedule();
        assert!(p.tasks[1].critical && !p.tasks[2].critical && p.tasks[2].slack == 6 * DAY_MIN);
        p.tasks[3].preds[0].kind = LinkType::FS;
        p.schedule();
        assert!(p.tasks[1].critical && p.tasks[2].critical && p.tasks[2].slack == 0);
    }

    #[test]
    fn a_summary_task_has_no_finish_links_into_it() {
        let mut p = outline(&[("Phase", 1, 0), ("A", 2, 1), ("B", 2, 1), ("X", 1, 5)]);
        p.schedule();
        assert!(p.parse_preds(0, "4FF").is_err() && p.parse_preds(0, "4SF").is_err() && p.parse_preds(0, "4SS").is_ok() && p.parse_preds(1, "4FF").is_ok());
        p.tasks[0].preds.push(Link { pred: 4, kind: LinkType::FF, lag: 0 });
        p.schedule();
        assert_eq!((p.tasks[1].start, p.tasks[2].start), (dt(2026, 12, 7, 8), dt(2026, 12, 7, 8)));
    }

    #[test]
    fn links_from_summaries_scale_with_the_tasks() {
        let mut rows = vec![];
        for _ in 0..10 { rows.push(("Phase", 1, 0)); rows.extend(std::iter::repeat_n(("Task", 2, 1), 300)); }
        let mut p = outline(&rows);
        for k in 1..10 { let prev = p.tasks[(k - 1) * 301].uid; p.tasks[k * 301].preds.push(Link { pred: prev, kind: LinkType::FS, lag: 0 }); }
        p.schedule();
        assert_eq!(p.tasks[9 * 301 + 1].start, p.tasks[8 * 301].finish + Duration::hours(15));
        assert!(p.tasks.iter().filter(|t| !t.summary).all(|t| t.critical));
    }

    #[test]
    fn a_task_gets_its_own_values_back_when_it_stops_being_a_summary() {
        let mut p = outline(&[("X", 1, 5), ("Y", 1, 2)]);
        (p.tasks[0].task_type, p.tasks[1].percent, p.tasks[1].actual_start) = (TaskType::FixedUnits, 40, Some(dt(2026, 12, 7, 8)));
        p.schedule();
        p.tasks[1].level = 2;
        p.schedule();
        assert_eq!((p.tasks[0].task_type, p.tasks[0].duration, p.tasks[0].percent), (TaskType::FixedDuration, 2 * DAY_MIN, 40));
        p.tasks[1].level = 1;
        p.schedule();
        assert_eq!((p.tasks[0].task_type, p.tasks[0].duration, p.tasks[0].percent), (TaskType::FixedUnits, 5 * DAY_MIN, 0));
        assert!(!p.tasks[0].summary && p.tasks[0].own.is_none());
    }

    #[test]
    fn milestones_do_not_count_toward_a_summary_percent_complete() {
        let mut p = outline(&[("Phase", 1, 0), ("A", 2, 0), ("Done", 2, 0)]);
        (p.tasks[1].duration, p.tasks[1].percent, p.tasks[2].milestone) = (60, 100, true);
        p.schedule();
        assert_eq!(p.tasks[0].percent, 100);
        p.tasks[1].duration = 0;
        p.schedule();
        assert_eq!(p.tasks[0].percent, 50);
    }

    #[test]
    fn a_repeated_uid_links_to_the_first_task_with_it() {
        let mut p = outline(&[("A", 1, 2), ("A again", 1, 5), ("B", 1, 1)]);
        p.tasks[1].uid = 1;
        p.tasks[2].preds.push(Link { pred: 1, kind: LinkType::FS, lag: 0 });
        p.schedule();
        assert_eq!((p.index_of_uid(1), p.tasks[2].start), (Some(0), dt(2026, 12, 9, 8)));
    }

    #[test]
    fn a_pasted_copy_is_not_linked_to_its_own_summary() {
        let mut p = outline(&[("Design", 1, 0), ("A", 2, 1), ("Review", 1, 1)]);
        p.tasks[2].preds.push(Link { pred: 1, kind: LinkType::FS, lag: 0 });
        p.schedule();
        let clip = p.copy_rows(&[2]);
        assert_eq!(p.paste_rows(&clip, 2, 2), vec![2]);
        assert!(p.tasks[2].level == 2 && p.tasks[2].preds.is_empty());
        let rows = p.paste_rows(&clip, p.tasks.len(), 1);
        assert_eq!(p.tasks[rows[0]].preds, vec![Link { pred: 1, kind: LinkType::FS, lag: 0 }]);
        p.schedule();
        let mut uids: Vec<u32> = p.tasks.iter().map(|t| t.uid).collect();
        uids.sort_unstable();
        uids.dedup();
        assert!(!p.cycle_warning && uids.len() == p.tasks.len());
    }
}
