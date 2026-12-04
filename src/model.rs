//! Project data model, working-time calendar and the scheduling engine.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Working minutes in one day (08:00-12:00, 13:00-17:00).
pub const DAY_MIN: i64 = 480;
pub const WEEK_MIN: i64 = DAY_MIN * 5;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash)]
pub enum LinkType {
    FS,
    SS,
    FF,
    SF,
}

impl LinkType {
    pub fn label(self) -> &'static str {
        match self {
            LinkType::FS => "FS",
            LinkType::SS => "SS",
            LinkType::FF => "FF",
            LinkType::SF => "SF",
        }
    }
    pub fn long_label(self) -> &'static str {
        match self {
            LinkType::FS => "Finish-to-Start (FS)",
            LinkType::SS => "Start-to-Start (SS)",
            LinkType::FF => "Finish-to-Finish (FF)",
            LinkType::SF => "Start-to-Finish (SF)",
        }
    }
    pub const ALL: [LinkType; 4] = [LinkType::FS, LinkType::SS, LinkType::FF, LinkType::SF];
    /// MS Project XML numbering: 0=FF 1=FS 2=SF 3=SS
    pub fn from_ms(n: i64) -> LinkType {
        match n {
            0 => LinkType::FF,
            2 => LinkType::SF,
            3 => LinkType::SS,
            _ => LinkType::FS,
        }
    }
    pub fn to_ms(self) -> i64 {
        match self {
            LinkType::FF => 0,
            LinkType::FS => 1,
            LinkType::SF => 2,
            LinkType::SS => 3,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Link {
    pub pred: u32,
    pub kind: LinkType,
    /// Lag in working minutes (may be negative = lead).
    pub lag: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum TaskMode {
    Auto,
    Manual,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Task {
    pub uid: u32,
    pub name: String,
    /// Outline level, 1 = top level.
    pub level: u32,
    /// Duration in working minutes.
    pub duration: i64,
    pub mode: TaskMode,
    /// Start for manually scheduled tasks.
    pub manual_start: Option<NaiveDateTime>,
    /// "Start No Earlier Than" constraint for automatically scheduled tasks.
    pub constraint: Option<NaiveDateTime>,
    pub percent: u8,
    pub milestone: bool,
    pub preds: Vec<Link>,
    pub resources: Vec<u32>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub baseline: Option<(NaiveDateTime, NaiveDateTime)>,
    /// Values of the project's custom fields, by field index (see `Project::custom_fields`).
    #[serde(default)]
    pub custom: Vec<String>,

    // ---- computed by the scheduler ----
    #[serde(skip)]
    pub start: NaiveDateTime,
    #[serde(skip)]
    pub finish: NaiveDateTime,
    #[serde(skip)]
    pub summary: bool,
    #[serde(skip)]
    pub critical: bool,
    /// Total slack in working minutes.
    #[serde(skip)]
    pub slack: i64,
    #[serde(skip)]
    pub es: i64,
    #[serde(skip)]
    pub ef: i64,
    #[serde(skip)]
    pub overallocated: bool,
}

impl Task {
    pub fn new(uid: u32, name: &str, duration: i64) -> Task {
        Task {
            uid,
            name: name.to_string(),
            level: 1,
            duration,
            mode: TaskMode::Auto,
            manual_start: None,
            constraint: None,
            percent: 0,
            milestone: false,
            preds: vec![],
            resources: vec![],
            notes: String::new(),
            collapsed: false,
            baseline: None,
            custom: vec![],
            start: NaiveDateTime::default(),
            finish: NaiveDateTime::default(),
            summary: false,
            critical: false,
            slack: 0,
            es: 0,
            ef: 0,
            overallocated: false,
        }
    }
    pub fn is_milestone(&self) -> bool {
        !self.summary && (self.milestone || self.duration == 0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum ResKind {
    Work,
    Material,
    Cost,
}

impl ResKind {
    pub fn label(self) -> &'static str {
        match self {
            ResKind::Work => "Work",
            ResKind::Material => "Material",
            ResKind::Cost => "Cost",
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Resource {
    pub uid: u32,
    pub name: String,
    pub initials: String,
    pub group: String,
    pub kind: ResKind,
    /// 1.0 = 100 %
    pub max_units: f64,
    /// Standard rate per hour.
    pub rate: f64,
    #[serde(default)]
    pub cost_per_use: f64,
    #[serde(skip)]
    pub overallocated: bool,
}

impl Resource {
    pub fn new(uid: u32, name: &str) -> Resource {
        let initials: String = name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .collect::<String>()
            .to_uppercase();
        Resource {
            uid,
            name: name.to_string(),
            initials,
            group: String::new(),
            kind: ResKind::Work,
            max_units: 1.0,
            rate: 0.0,
            cost_per_use: 0.0,
            overallocated: false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Project {
    pub name: String,
    #[serde(default)]
    pub manager: String,
    pub start: NaiveDate,
    #[serde(default)]
    pub status_date: Option<NaiveDate>,
    pub tasks: Vec<Task>,
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub holidays: Vec<NaiveDate>,
    #[serde(default)]
    pub currency: String,
    pub next_uid: u32,
    pub next_res_uid: u32,
    /// Where the data came from (e.g. "MPP 2010-2019 file"), only informative.
    #[serde(default)]
    pub source: String,
    /// Extra task columns defined in the file (e.g. a "Planned % Complete" number field).
    #[serde(default)]
    pub custom_fields: Vec<CustomField>,
    /// Order of the movable Grid columns (column keys), saved with the project.
    #[serde(default)]
    pub grid_order: Vec<String>,
    /// Grid columns the user has hidden (column keys).
    #[serde(default)]
    pub grid_hidden: Vec<String>,
    #[serde(skip)]
    pub cycle_warning: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct CustomField {
    /// Name shown in the column header.
    pub name: String,
    /// Underlying field, e.g. "Number2" or "Text1".
    pub field: String,
    /// Field id used in project XML files (0 when unknown).
    #[serde(default)]
    pub field_id: u32,
    pub numeric: bool,
}

impl Project {
    pub fn custom_value(&self, row: usize, k: usize) -> &str {
        self.tasks.get(row).and_then(|t| t.custom.get(k)).map(|s| s.as_str()).unwrap_or("")
    }
    pub fn set_custom_value(&mut self, row: usize, k: usize, v: String) {
        if let Some(t) = self.tasks.get_mut(row) {
            if t.custom.len() <= k {
                t.custom.resize(k + 1, String::new());
            }
            t.custom[k] = v;
        }
    }
}

/// Microsoft Project's name for a custom task field ("Text2", "Number6" ...), from the low 16
/// bits of its field id (the full id is `0x0B40_0000 + id`).
pub fn task_field_name(id: u16) -> Option<String> {
    match id {
        51 | 54 | 57 | 60 | 63 => Some(format!("Text{}", (id - 51) / 3 + 1)),
        66..=70 => Some(format!("Text{}", id - 60)),
        317..=336 => Some(format!("Text{}", id - 306)),
        87..=91 => Some(format!("Number{}", id - 86)),
        302..=316 => Some(format!("Number{}", id - 296)),
        _ => None,
    }
}

/// The field id (low 16 bits) for a custom task field name such as "Text2".
pub fn task_field_id(name: &str) -> Option<u16> {
    (0..400u16).find(|&id| task_field_name(id).is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))
}

/// Number shown the way a custom number field is shown: up to two decimals.
pub fn fmt_custom_number(v: f64) -> String {
    let s = format!("{:.2}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

// ---------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------

fn epoch_monday() -> NaiveDate {
    NaiveDate::from_ymd_opt(2001, 1, 1).unwrap() // a Monday
}

pub fn is_weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// Number of Mon-Fri days in [epoch, d).
fn weekdays_before(d: NaiveDate) -> i64 {
    let days = (d - epoch_monday()).num_days();
    let w = days.div_euclid(7);
    let r = days.rem_euclid(7);
    w * 5 + r.min(5)
}

pub struct Calendar {
    holidays: Vec<NaiveDate>, // sorted, weekday holidays only
    start: NaiveDate,
    base: i64,
}

impl Calendar {
    pub fn new(start: NaiveDate, holidays: &[NaiveDate]) -> Calendar {
        let mut h: Vec<NaiveDate> = holidays.iter().copied().filter(|d| !is_weekend(*d)).collect();
        h.sort();
        h.dedup();
        let mut c = Calendar { holidays: h, start, base: 0 };
        c.base = c.abs_index(start);
        c
    }
    pub fn is_work_day(&self, d: NaiveDate) -> bool {
        !is_weekend(d) && self.holidays.binary_search(&d).is_err()
    }
    fn abs_index(&self, d: NaiveDate) -> i64 {
        let hol = self.holidays.partition_point(|h| *h < d) as i64;
        weekdays_before(d) - hol
    }
    /// Working-day index of a date relative to the project start (count of working days before it).
    pub fn day_index(&self, d: NaiveDate) -> i64 {
        self.abs_index(d) - self.base
    }
    /// The date of the n-th working day (0 = first working day on/after project start).
    pub fn nth_work_day(&self, n: i64) -> NaiveDate {
        let target = self.base + n;
        let mut d = epoch_monday() + Duration::days(target.div_euclid(5) * 7 + target.rem_euclid(5));
        // step back until we are not past the target
        while self.abs_index(d) > target {
            d -= Duration::days(7);
        }
        let mut guard = 0;
        while !(self.abs_index(d) == target && self.is_work_day(d)) && guard < 4000 {
            d += Duration::days(1);
            guard += 1;
        }
        d
    }
    /// Working minutes since project start for a moment in time.
    pub fn to_w(&self, dt: NaiveDateTime) -> i64 {
        let d = dt.date();
        let base = self.day_index(d) * DAY_MIN;
        if !self.is_work_day(d) {
            return base;
        }
        let m = (dt.time().hour() * 60 + dt.time().minute()) as i64;
        let within = if m <= 480 {
            0
        } else if m <= 720 {
            m - 480
        } else if m <= 780 {
            240
        } else if m <= 1020 {
            240 + (m - 780)
        } else {
            480
        };
        base + within
    }
    fn time_of(r: i64) -> NaiveTime {
        let mins = if r < 240 { 480 + r } else { 780 + (r - 240) };
        NaiveTime::from_hms_opt((mins / 60) as u32, (mins % 60) as u32, 0).unwrap()
    }
    /// Convert working minutes to a start moment (beginning of a working period).
    pub fn from_w_start(&self, w: i64) -> NaiveDateTime {
        let day = w.div_euclid(DAY_MIN);
        let r = w.rem_euclid(DAY_MIN);
        self.nth_work_day(day).and_time(Self::time_of(r))
    }
    /// Convert working minutes to a finish moment (end of a working period).
    pub fn from_w_finish(&self, w: i64) -> NaiveDateTime {
        let day = w.div_euclid(DAY_MIN);
        let r = w.rem_euclid(DAY_MIN);
        if r == 0 {
            self.nth_work_day(day - 1).and_time(NaiveTime::from_hms_opt(17, 0, 0).unwrap())
        } else if r == 240 {
            self.nth_work_day(day).and_time(NaiveTime::from_hms_opt(12, 0, 0).unwrap())
        } else {
            self.nth_work_day(day).and_time(Self::time_of(r))
        }
    }
}

// ---------------------------------------------------------------------------
// Formatting / parsing helpers
// ---------------------------------------------------------------------------

pub fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{:.2}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

pub fn fmt_duration(min: i64) -> String {
    let d = min as f64 / DAY_MIN as f64;
    if d == 1.0 {
        "1 day".into()
    } else {
        format!("{} days", fmt_num(d))
    }
}

pub fn fmt_lag(min: i64) -> String {
    if min == 0 {
        return String::new();
    }
    let sign = if min > 0 { "+" } else { "-" };
    let a = min.abs();
    if a % WEEK_MIN == 0 {
        let w = a / WEEK_MIN;
        format!("{sign}{} {}", w, if w == 1 { "wk" } else { "wks" })
    } else if a % DAY_MIN == 0 || a >= DAY_MIN {
        let d = a as f64 / DAY_MIN as f64;
        format!("{sign}{} {}", fmt_num(d), if d == 1.0 { "day" } else { "days" })
    } else {
        format!("{sign}{} hrs", fmt_num(a as f64 / 60.0))
    }
}

/// Parse "3", "3d", "2.5 days", "4h", "2w", "1mo", "30m". Default unit: days.
pub fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches('?').trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    let num_end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',' || c == '-' || c == '+'))
        .unwrap_or(s.len());
    let num: f64 = s[..num_end].replace(',', ".").trim().parse().ok()?;
    let unit = s[num_end..].trim();
    let per = if unit.is_empty() || unit.starts_with('d') || unit.starts_with('g') {
        DAY_MIN as f64
    } else if unit.starts_with("mo") || unit.starts_with("ay") {
        (DAY_MIN * 20) as f64
    } else if unit.starts_with('m') || unit.starts_with("dk") {
        1.0
    } else if unit.starts_with('h') || unit.starts_with('s') {
        60.0
    } else if unit.starts_with('w') || unit.starts_with('h') {
        WEEK_MIN as f64
    } else {
        return None;
    };
    Some((num * per).round() as i64)
}

pub fn fmt_date(dt: NaiveDateTime) -> String {
    dt.format("%a %d %b %Y").to_string()
}
pub fn fmt_date_short(d: NaiveDate) -> String {
    d.format("%a %d %b %Y").to_string()
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    let fmts = [
        "%a %d %b %Y",
        "%d %b %Y",
        "%a %d %b %y",
        "%d %b %y",
        "%Y-%m-%d",
        "%d.%m.%Y",
        "%d.%m.%y",
        "%m/%d/%Y",
        "%m/%d/%y",
        "%a %m/%d/%y",
        "%a %m/%d/%Y",
        "%b %d %Y",
        "%b %d, %Y",
    ];
    for f in fmts {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return Some(d);
        }
    }
    // try ISO datetime
    if s.len() >= 10 {
        if let Ok(d) = NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d") {
            return Some(d);
        }
    }
    None
}

pub fn money(v: f64, cur: &str) -> String {
    let neg = v < 0.0;
    let cents = (v.abs() * 100.0).round() as i64;
    let whole = cents / 100;
    let frac = cents % 100;
    let mut digits = whole.to_string();
    let mut out = String::new();
    while digits.len() > 3 {
        let tail = digits.split_off(digits.len() - 3);
        out = format!(",{}{}", tail, out);
    }
    out = format!("{}{}", digits, out);
    let sym = if cur.is_empty() { "$" } else { cur };
    format!("{}{}{}.{:02}", if neg { "-" } else { "" }, sym, out, frac)
}

// ---------------------------------------------------------------------------
// Project operations
// ---------------------------------------------------------------------------

impl Project {
    pub fn new_blank(start: NaiveDate) -> Project {
        let mut start = start;
        while is_weekend(start) {
            start += Duration::days(1);
        }
        Project {
            name: "Project1".into(),
            manager: String::new(),
            start,
            status_date: None,
            tasks: vec![],
            resources: vec![],
            holidays: vec![],
            currency: "$".into(),
            next_uid: 1,
            next_res_uid: 1,
            source: String::new(),
            custom_fields: vec![],
            grid_order: vec![],
            grid_hidden: vec![],
            cycle_warning: false,
        }
    }

    pub fn calendar(&self) -> Calendar {
        Calendar::new(self.start, &self.holidays)
    }

    pub fn alloc_uid(&mut self) -> u32 {
        let max = self.tasks.iter().map(|t| t.uid).max().unwrap_or(0);
        let u = self.next_uid.max(max + 1);
        self.next_uid = u + 1;
        u
    }
    pub fn alloc_res_uid(&mut self) -> u32 {
        let max = self.resources.iter().map(|r| r.uid).max().unwrap_or(0);
        let u = self.next_res_uid.max(max + 1);
        self.next_res_uid = u + 1;
        u
    }

    pub fn index_of_uid(&self, uid: u32) -> Option<usize> {
        self.tasks.iter().position(|t| t.uid == uid)
    }
    pub fn res_by_uid(&self, uid: u32) -> Option<&Resource> {
        self.resources.iter().find(|r| r.uid == uid)
    }

    /// Parent index for each task (None for top level).
    pub fn parents(&self) -> Vec<Option<usize>> {
        let mut out = vec![None; self.tasks.len()];
        let mut stack: Vec<usize> = vec![];
        for (i, t) in self.tasks.iter().enumerate() {
            while let Some(&top) = stack.last() {
                if self.tasks[top].level >= t.level {
                    stack.pop();
                } else {
                    break;
                }
            }
            out[i] = stack.last().copied();
            stack.push(i);
        }
        out
    }

    /// Index range of descendants of task i (exclusive end).
    pub fn subtree_end(&self, i: usize) -> usize {
        let lvl = self.tasks[i].level;
        let mut j = i + 1;
        while j < self.tasks.len() && self.tasks[j].level > lvl {
            j += 1;
        }
        j
    }

    /// Make the outline consistent (first task level 1, no jumps of more than one level).
    pub fn normalize_levels(&mut self) {
        let mut prev = 0u32;
        for t in self.tasks.iter_mut() {
            if t.level < 1 {
                t.level = 1;
            }
            if t.level > prev + 1 {
                t.level = prev + 1;
            }
            prev = t.level;
        }
    }

    pub fn wbs_numbers(&self) -> Vec<String> {
        let mut counters: Vec<u32> = vec![];
        let mut out = Vec::with_capacity(self.tasks.len());
        for t in &self.tasks {
            let l = t.level.max(1) as usize;
            counters.truncate(l);
            while counters.len() < l {
                counters.push(0);
            }
            counters[l - 1] += 1;
            out.push(counters.iter().map(|c| c.to_string()).collect::<Vec<_>>().join("."));
        }
        out
    }

    /// Would adding link pred -> succ create a cycle?
    pub fn creates_cycle(&self, pred_uid: u32, succ_uid: u32) -> bool {
        if pred_uid == succ_uid {
            return true;
        }
        // successors map
        let mut succs: HashMap<u32, Vec<u32>> = HashMap::new();
        for t in &self.tasks {
            for l in &t.preds {
                succs.entry(l.pred).or_default().push(t.uid);
            }
        }
        // also parent/child relations count (a task linked to its own ancestor)
        let parents = self.parents();
        let anc = |uid: u32| -> Vec<u32> {
            let mut v = vec![];
            if let Some(mut i) = self.index_of_uid(uid) {
                while let Some(p) = parents[i] {
                    v.push(self.tasks[p].uid);
                    i = p;
                }
            }
            v
        };
        if anc(succ_uid).contains(&pred_uid) || anc(pred_uid).contains(&succ_uid) {
            return true;
        }
        let mut stack = vec![succ_uid];
        let mut seen = HashSet::new();
        while let Some(u) = stack.pop() {
            if u == pred_uid {
                return true;
            }
            if !seen.insert(u) {
                continue;
            }
            if let Some(v) = succs.get(&u) {
                stack.extend(v.iter().copied());
            }
        }
        false
    }

    pub fn task_cost(&self, t: &Task) -> f64 {
        let hours = t.duration as f64 / 60.0;
        t.resources
            .iter()
            .filter_map(|u| self.res_by_uid(*u))
            .map(|r| match r.kind {
                ResKind::Work => r.rate * hours + r.cost_per_use,
                _ => r.rate + r.cost_per_use,
            })
            .sum()
    }
    pub fn task_work_hours(&self, t: &Task) -> f64 {
        let hours = t.duration as f64 / 60.0;
        let n = t
            .resources
            .iter()
            .filter_map(|u| self.res_by_uid(*u))
            .filter(|r| r.kind == ResKind::Work)
            .count();
        hours * n as f64
    }

    /// Cost/work of a task including the rolled-up values for summaries.
    pub fn rollup_cost_work(&self) -> Vec<(f64, f64)> {
        let n = self.tasks.len();
        let mut out = vec![(0.0, 0.0); n];
        for i in (0..n).rev() {
            if self.tasks[i].summary {
                let end = self.subtree_end(i);
                let mut c = 0.0;
                let mut w = 0.0;
                for j in i + 1..end {
                    if !self.tasks[j].summary {
                        c += out[j].0;
                        w += out[j].1;
                    }
                }
                out[i] = (c, w);
            } else {
                out[i] = (self.task_cost(&self.tasks[i]), self.task_work_hours(&self.tasks[i]));
            }
        }
        out
    }

    pub fn finish_date(&self) -> NaiveDateTime {
        self.tasks
            .iter()
            .map(|t| t.finish)
            .max()
            .unwrap_or_else(|| self.start.and_hms_opt(17, 0, 0).unwrap())
    }
    pub fn start_moment(&self) -> NaiveDateTime {
        self.tasks
            .iter()
            .map(|t| t.start)
            .min()
            .unwrap_or_else(|| self.start.and_hms_opt(8, 0, 0).unwrap())
            .min(self.start.and_hms_opt(8, 0, 0).unwrap())
    }

    // -----------------------------------------------------------------------
    // Scheduling
    // -----------------------------------------------------------------------

    pub fn schedule(&mut self) {
        let n = self.tasks.len();
        let cal = self.calendar();
        let parents = self.parents();
        for i in 0..n {
            self.tasks[i].summary = i + 1 < n && self.tasks[i + 1].level > self.tasks[i].level;
        }
        let uid_idx: HashMap<u32, usize> = self.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();

        // Effective links for each leaf: its own plus those of its ancestors.
        let mut eff: Vec<Vec<(usize, LinkType, i64)>> = vec![vec![]; n];
        for i in 0..n {
            if self.tasks[i].summary {
                continue;
            }
            let mut j = Some(i);
            while let Some(k) = j {
                for l in &self.tasks[k].preds {
                    if let Some(&p) = uid_idx.get(&l.pred) {
                        eff[i].push((p, l.kind, l.lag));
                    }
                }
                j = parents[k];
            }
        }
        let constraint_w: Vec<Option<i64>> = self
            .tasks
            .iter()
            .map(|t| match t.mode {
                TaskMode::Manual => Some(cal.to_w(t.manual_start.unwrap_or_else(|| self.start.and_hms_opt(8, 0, 0).unwrap()))),
                TaskMode::Auto => t.constraint.map(|c| cal.to_w(c)),
            })
            .collect();

        let mut es = vec![0i64; n];
        let mut ef: Vec<i64> = self.tasks.iter().map(|t| t.duration).collect();
        let mut converged = false;
        for _pass in 0..(n + 2).min(400) {
            let mut changed = false;
            for i in 0..n {
                let t = &self.tasks[i];
                if t.summary {
                    continue;
                }
                let dur = t.duration.max(0);
                let new_es = if t.mode == TaskMode::Manual {
                    constraint_w[i].unwrap_or(0)
                } else {
                    let mut v = constraint_w[i].unwrap_or(0).max(0);
                    for &(p, kind, lag) in &eff[i] {
                        let cand = match kind {
                            LinkType::FS => ef[p] + lag,
                            LinkType::SS => es[p] + lag,
                            LinkType::FF => ef[p] + lag - dur,
                            LinkType::SF => es[p] + lag - dur,
                        };
                        v = v.max(cand);
                    }
                    v
                };
                if new_es != es[i] || ef[i] != new_es + dur {
                    es[i] = new_es;
                    ef[i] = new_es + dur;
                    changed = true;
                }
            }
            // roll up summaries (bottom-up)
            for i in (0..n).rev() {
                if self.tasks[i].summary {
                    let end = self.subtree_end(i);
                    let mut s = i64::MAX;
                    let mut f = i64::MIN;
                    for j in i + 1..end {
                        if !self.tasks[j].summary || j == i + 1 || true {
                            s = s.min(es[j]);
                            f = f.max(ef[j]);
                        }
                    }
                    if s == i64::MAX {
                        s = 0;
                        f = 0;
                    }
                    if es[i] != s || ef[i] != f {
                        es[i] = s;
                        ef[i] = f;
                        changed = true;
                    }
                }
            }
            if !changed {
                converged = true;
                break;
            }
        }
        self.cycle_warning = !converged;

        // Backward pass for slack.
        let pf = (0..n).map(|i| ef[i]).max().unwrap_or(0);
        let mut lf = vec![pf; n];
        let mut ls: Vec<i64> = (0..n).map(|i| pf - (ef[i] - es[i])).collect();
        // successor lists of leaves (expanded to leaf successors through summaries)
        let mut succ: Vec<Vec<(usize, LinkType, i64)>> = vec![vec![]; n];
        for s in 0..n {
            for &(p, kind, lag) in &eff[s] {
                if self.tasks[p].summary {
                    let end = self.subtree_end(p);
                    for q in p + 1..end {
                        if !self.tasks[q].summary {
                            succ[q].push((s, kind, lag));
                        }
                    }
                } else {
                    succ[p].push((s, kind, lag));
                }
            }
        }
        for _pass in 0..(n + 2).min(400) {
            let mut changed = false;
            for i in (0..n).rev() {
                if self.tasks[i].summary {
                    continue;
                }
                let dur = ef[i] - es[i];
                let mut v = pf;
                for &(s, kind, lag) in &succ[i] {
                    let cand = match kind {
                        LinkType::FS => ls[s] - lag,
                        LinkType::SS => ls[s] - lag + dur,
                        LinkType::FF => lf[s] - lag,
                        LinkType::SF => lf[s] - lag + dur,
                    };
                    v = v.min(cand);
                }
                if v != lf[i] {
                    lf[i] = v;
                    ls[i] = v - dur;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        for i in 0..n {
            let t = &mut self.tasks[i];
            t.es = es[i];
            t.ef = ef[i];
            if t.summary {
                t.duration = ef[i] - es[i];
            }
            let ms = !t.summary && (t.duration == 0);
            t.start = if ms { cal.from_w_finish(es[i]) } else { cal.from_w_start(es[i]) };
            if ms && es[i] <= 0 {
                t.start = cal.from_w_start(es[i]);
            }
            t.finish = if ms { t.start } else { cal.from_w_finish(ef[i]) };
            if !t.summary {
                t.slack = lf[i] - ef[i];
                t.critical = t.slack <= 0;
            }
        }
        // summaries: critical if any child is critical, slack = min
        for i in (0..n).rev() {
            if self.tasks[i].summary {
                let end = self.subtree_end(i);
                let mut crit = false;
                let mut sl = i64::MAX;
                let mut work_done = 0.0;
                let mut work_total = 0.0;
                for j in i + 1..end {
                    if !self.tasks[j].summary {
                        crit |= self.tasks[j].critical;
                        sl = sl.min(self.tasks[j].slack);
                        let d = self.tasks[j].duration.max(1) as f64;
                        work_total += d;
                        work_done += d * self.tasks[j].percent as f64 / 100.0;
                    }
                }
                let t = &mut self.tasks[i];
                t.critical = crit;
                t.slack = if sl == i64::MAX { 0 } else { sl };
                t.percent = if work_total > 0.0 { (work_done / work_total * 100.0).round() as u8 } else { 0 };
            }
        }
        self.compute_overallocation();
    }

    fn compute_overallocation(&mut self) {
        for t in self.tasks.iter_mut() {
            t.overallocated = false;
        }
        let mut res_over: HashSet<u32> = HashSet::new();
        let mut per_res: HashMap<u32, Vec<(i64, i64, usize)>> = HashMap::new();
        for (i, t) in self.tasks.iter().enumerate() {
            if t.summary || t.duration == 0 {
                continue;
            }
            for r in &t.resources {
                per_res.entry(*r).or_default().push((t.es, t.ef, i));
            }
        }
        let mut over_tasks: HashSet<usize> = HashSet::new();
        for (r, mut v) in per_res {
            let units = self.res_by_uid(r).map(|x| x.max_units).unwrap_or(1.0);
            let kind = self.res_by_uid(r).map(|x| x.kind).unwrap_or(ResKind::Work);
            if kind != ResKind::Work {
                continue;
            }
            v.sort();
            // sweep: count concurrent tasks
            let mut events: Vec<(i64, i32, usize)> = vec![];
            for &(s, f, i) in &v {
                events.push((s, 1, i));
                events.push((f, -1, i));
            }
            events.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut active: Vec<usize> = vec![];
            for (_, d, i) in events {
                if d > 0 {
                    active.push(i);
                    if active.len() as f64 > units + 1e-9 {
                        res_over.insert(r);
                        over_tasks.extend(active.iter().copied());
                    }
                } else if let Some(p) = active.iter().position(|x| *x == i) {
                    active.remove(p);
                }
            }
        }
        for r in self.resources.iter_mut() {
            r.overallocated = res_over.contains(&r.uid);
        }
        for i in over_tasks {
            self.tasks[i].overallocated = true;
        }
    }

    /// After importing a file every task carries its original start as a constraint.
    /// Drop the constraints that the links already explain, so the plan behaves naturally.
    pub fn relax_import_constraints(&mut self) {
        self.schedule();
        let cal = self.calendar();
        let uid_idx: HashMap<u32, usize> = self.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
        let parents = self.parents();
        let n = self.tasks.len();
        let mut drop = vec![false; n];
        for i in 0..n {
            let t = &self.tasks[i];
            if t.summary {
                continue;
            }
            let Some(c) = t.constraint else { continue };
            let cw = cal.to_w(c);
            let mut v = 0i64;
            let mut j = Some(i);
            while let Some(k) = j {
                for l in &self.tasks[k].preds {
                    if let Some(&p) = uid_idx.get(&l.pred) {
                        let pt = &self.tasks[p];
                        let cand = match l.kind {
                            LinkType::FS => pt.ef + l.lag,
                            LinkType::SS => pt.es + l.lag,
                            LinkType::FF => pt.ef + l.lag - t.duration,
                            LinkType::SF => pt.es + l.lag - t.duration,
                        };
                        v = v.max(cand);
                    }
                }
                j = parents[k];
            }
            if v >= cw {
                drop[i] = true;
            }
        }
        for i in 0..n {
            if drop[i] || self.tasks[i].summary {
                self.tasks[i].constraint = None;
            }
        }
        self.schedule();
    }

    pub fn set_baseline(&mut self) {
        for t in self.tasks.iter_mut() {
            t.baseline = Some((t.start, t.finish));
        }
    }

    /// Build "2FS+1 day, 3" style text using row IDs.
    pub fn pred_text(&self, t: &Task) -> String {
        t.preds
            .iter()
            .filter_map(|l| {
                let idx = self.index_of_uid(l.pred)?;
                let mut s = (idx + 1).to_string();
                if l.kind != LinkType::FS || l.lag != 0 {
                    s.push_str(l.kind.label());
                }
                s.push_str(&fmt_lag(l.lag));
                Some(s)
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Parse predecessor text for task `ti`. Returns error message on failure.
    pub fn parse_preds(&self, ti: usize, text: &str) -> Result<Vec<Link>, String> {
        let mut out = vec![];
        for part in text.split([',', ';']) {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
            let id: usize = digits.parse().map_err(|_| format!("'{p}' is not a valid predecessor"))?;
            if id == 0 || id > self.tasks.len() {
                return Err(format!("There is no task with ID {id}"));
            }
            let rest = p[digits.len()..].trim().to_uppercase();
            let (kind, rest) = if rest.starts_with("FS") {
                (LinkType::FS, &rest[2..])
            } else if rest.starts_with("SS") {
                (LinkType::SS, &rest[2..])
            } else if rest.starts_with("FF") {
                (LinkType::FF, &rest[2..])
            } else if rest.starts_with("SF") {
                (LinkType::SF, &rest[2..])
            } else {
                (LinkType::FS, &rest[..])
            };
            let rest = rest.trim();
            let lag = if rest.is_empty() {
                0
            } else {
                let neg = rest.starts_with('-');
                let v = parse_duration(rest.trim_start_matches(['+', '-'])).ok_or_else(|| format!("Can't read the lag '{rest}'"))?;
                if neg {
                    -v
                } else {
                    v
                }
            };
            let pred_uid = self.tasks[id - 1].uid;
            if id - 1 == ti {
                return Err("A task can't be linked to itself".into());
            }
            out.push(Link { pred: pred_uid, kind, lag });
        }
        // cycle check on a copy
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

    pub fn resource_names(&self, t: &Task) -> String {
        t.resources
            .iter()
            .filter_map(|u| self.res_by_uid(*u).map(|r| r.name.clone()))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Set resources from a comma separated list; unknown names become new resources.
    pub fn set_resource_names(&mut self, ti: usize, text: &str) {
        let mut uids = vec![];
        for name in text.split([',', ';']) {
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let uid = if let Some(r) = self.resources.iter().find(|r| r.name.eq_ignore_ascii_case(name)) {
                r.uid
            } else {
                let uid = self.alloc_res_uid();
                self.resources.push(Resource::new(uid, name));
                uid
            };
            if !uids.contains(&uid) {
                uids.push(uid);
            }
        }
        self.tasks[ti].resources = uids;
    }

    /// Remove a task (and its subtree) and any links pointing at removed tasks.
    pub fn delete_rows(&mut self, rows: &[usize]) {
        let mut remove: HashSet<usize> = HashSet::new();
        for &r in rows {
            if r < self.tasks.len() {
                let end = self.subtree_end(r);
                remove.extend(r..end);
            }
        }
        let removed_uids: HashSet<u32> = remove.iter().map(|&i| self.tasks[i].uid).collect();
        let mut i = 0;
        self.tasks.retain(|_| {
            let keep = !remove.contains(&i);
            i += 1;
            keep
        });
        for t in self.tasks.iter_mut() {
            t.preds.retain(|l| !removed_uids.contains(&l.pred));
        }
        self.normalize_levels();
    }

    pub fn sample(today: NaiveDate) -> Project {
        // Start on the Monday two weeks before today so progress and the today line are visible.
        let mut start = today - Duration::days(14);
        while start.weekday() != Weekday::Mon {
            start -= Duration::days(1);
        }
        let mut p = Project::new_blank(start);
        p.name = "Office Relocation".into();
        p.manager = "Project Manager".into();
        let res = [
            ("Alex Morgan", "Management", 65.0),
            ("Sam Rivera", "Facilities", 45.0),
            ("Jordan Lee", "IT", 55.0),
            ("Taylor Kim", "IT", 50.0),
            ("Moving Crew", "Vendors", 80.0),
        ];
        for (n, g, rate) in res {
            let uid = p.alloc_res_uid();
            let mut r = Resource::new(uid, n);
            r.group = g.into();
            r.rate = rate;
            p.resources.push(r);
        }
        // (level, name, days, preds (row ids), resources (uids), percent)
        let rows: Vec<(u32, &str, f64, Vec<(usize, LinkType, f64)>, Vec<u32>, u8)> = vec![
            (1, "Planning", 0.0, vec![], vec![], 0),
            (2, "Define requirements", 3.0, vec![], vec![1], 100),
            (2, "Select new location", 5.0, vec![(2, LinkType::FS, 0.0)], vec![1, 2], 100),
            (2, "Sign lease", 0.0, vec![(3, LinkType::FS, 0.0)], vec![1], 100),
            (1, "Preparation", 0.0, vec![], vec![], 0),
            (2, "Floor plan and seating", 4.0, vec![(4, LinkType::FS, 0.0)], vec![2], 60),
            (2, "Order furniture", 2.0, vec![(6, LinkType::SS, 2.0)], vec![2], 20),
            (2, "Network design", 5.0, vec![(4, LinkType::FS, 0.0)], vec![3], 40),
            (2, "Order network equipment", 2.0, vec![(8, LinkType::FS, 0.0)], vec![4], 0),
            (2, "Hire moving company", 3.0, vec![(4, LinkType::FS, 1.0)], vec![1], 30),
            (1, "Moving", 0.0, vec![], vec![], 0),
            (2, "Install network and phones", 4.0, vec![(9, LinkType::FS, 2.0)], vec![3, 4], 0),
            (2, "Furniture delivery", 2.0, vec![(7, LinkType::FS, 5.0)], vec![5], 0),
            (2, "Pack offices", 3.0, vec![(10, LinkType::FS, 0.0)], vec![2, 5], 0),
            (2, "Moving weekend", 2.0, vec![(12, LinkType::FS, 0.0), (13, LinkType::FS, 0.0), (14, LinkType::FS, 0.0)], vec![5], 0),
            (1, "Wrap-up", 0.0, vec![], vec![], 0),
            (2, "Unpack and set up desks", 3.0, vec![(15, LinkType::FS, 0.0)], vec![2, 3], 0),
            (2, "Post-move IT check", 2.0, vec![(17, LinkType::SS, 1.0)], vec![4], 0),
            (2, "Return old keys", 1.0, vec![(15, LinkType::FS, 0.0)], vec![1], 0),
            (2, "Move complete", 0.0, vec![(17, LinkType::FS, 0.0), (18, LinkType::FS, 0.0), (19, LinkType::FS, 0.0)], vec![], 0),
        ];
        for (lvl, name, days, _, res, pct) in &rows {
            let uid = p.alloc_uid();
            let mut t = Task::new(uid, name, (*days * DAY_MIN as f64) as i64);
            t.level = *lvl;
            t.resources = res.clone();
            t.percent = *pct;
            p.tasks.push(t);
        }
        for (i, (_, _, _, preds, _, _)) in rows.iter().enumerate() {
            for (id, kind, lag) in preds {
                let pu = p.tasks[id - 1].uid;
                p.tasks[i].preds.push(Link { pred: pu, kind: *kind, lag: (*lag * DAY_MIN as f64) as i64 });
            }
        }
        p.tasks[5].notes = "Confirm seating with each team lead before ordering furniture.".into();
        p.schedule();
        p.set_baseline();
        // Simulate a slip after the baseline was saved.
        p.tasks[7].duration = 6 * DAY_MIN;
        p.schedule();
        p
    }
}

pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_sunday() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_roundtrip() {
        let start = NaiveDate::from_ymd_opt(2014, 10, 17).unwrap();
        let cal = Calendar::new(start, &[]);
        assert_eq!(cal.from_w_start(0).to_string(), "2014-10-17 08:00:00");
        assert_eq!(cal.from_w_finish(480).to_string(), "2014-10-17 17:00:00");
        assert_eq!(cal.from_w_start(480).to_string(), "2014-10-20 08:00:00");
        let dt = NaiveDate::from_ymd_opt(2014, 11, 3).unwrap().and_hms_opt(17, 0, 0).unwrap();
        assert_eq!(cal.from_w_finish(cal.to_w(dt)), dt);
        assert_eq!(cal.from_w_start(-480).to_string(), "2014-10-16 08:00:00");
    }
}
