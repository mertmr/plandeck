//! Project data model and the scheduling engine.
//!
//! The model follows Microsoft Project: tasks with constraints, deadlines, actual dates, task
//! types and resource assignments (units and work); resources with their own calendars; and
//! working-time calendars (see `calendar.rs`). Dates are computed from those inputs by
//! `Project::schedule`, the way Microsoft Project computes them.

pub use crate::calendar::{Cal, CalException, Periods, WorkCalendar};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Weekday};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

/// Default working minutes in one day (Microsoft Project's "Hours per day" of 8).
pub const DAY_MIN: i64 = 480;
pub const WEEK_MIN: i64 = DAY_MIN * 5;
/// The largest UID a plan keeps when opened (Microsoft Project's own limit). Above it,
/// counting up for new tasks could run past the largest number a UID can hold.
pub const UID_LIMIT: u32 = i32::MAX as u32;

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

/// Microsoft Project's eight constraint types.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash)]
pub enum ConstraintType {
    /// As Soon As Possible
    Asap,
    /// As Late As Possible
    Alap,
    /// Must Start On
    Mso,
    /// Must Finish On
    Mfo,
    /// Start No Earlier Than
    Snet,
    /// Start No Later Than
    Snlt,
    /// Finish No Earlier Than
    Fnet,
    /// Finish No Later Than
    Fnlt,
}

impl ConstraintType {
    pub const ALL: [ConstraintType; 8] = [
        ConstraintType::Asap,
        ConstraintType::Alap,
        ConstraintType::Mso,
        ConstraintType::Mfo,
        ConstraintType::Snet,
        ConstraintType::Snlt,
        ConstraintType::Fnet,
        ConstraintType::Fnlt,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ConstraintType::Asap => "As Soon As Possible",
            ConstraintType::Alap => "As Late As Possible",
            ConstraintType::Mso => "Must Start On",
            ConstraintType::Mfo => "Must Finish On",
            ConstraintType::Snet => "Start No Earlier Than",
            ConstraintType::Snlt => "Start No Later Than",
            ConstraintType::Fnet => "Finish No Earlier Than",
            ConstraintType::Fnlt => "Finish No Later Than",
        }
    }
    pub fn needs_date(self) -> bool {
        !matches!(self, ConstraintType::Asap | ConstraintType::Alap)
    }
    /// Whether the constraint date is a finish date (otherwise a start date).
    pub fn on_finish(self) -> bool {
        matches!(self, ConstraintType::Mfo | ConstraintType::Fnet | ConstraintType::Fnlt)
    }
    /// Numbering used in Project XML and .mpp files.
    pub fn to_ms(self) -> i64 {
        ConstraintType::ALL.iter().position(|c| *c == self).unwrap() as i64
    }
    pub fn from_ms(n: i64) -> ConstraintType {
        ConstraintType::ALL.get(n as usize).copied().unwrap_or(ConstraintType::Asap)
    }
}

/// Which of duration, units and work stays put when one of the others changes.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum TaskType {
    FixedUnits,
    FixedDuration,
    FixedWork,
}

impl TaskType {
    pub const ALL: [TaskType; 3] = [TaskType::FixedUnits, TaskType::FixedDuration, TaskType::FixedWork];
    pub fn label(self) -> &'static str {
        match self {
            TaskType::FixedUnits => "Fixed Units",
            TaskType::FixedDuration => "Fixed Duration",
            TaskType::FixedWork => "Fixed Work",
        }
    }
    /// Project XML / .mpp numbering: 0 fixed units, 1 fixed duration, 2 fixed work.
    pub fn to_ms(self) -> i64 {
        match self {
            TaskType::FixedUnits => 0,
            TaskType::FixedDuration => 1,
            TaskType::FixedWork => 2,
        }
    }
    pub fn from_ms(n: i64) -> TaskType {
        match n {
            1 => TaskType::FixedDuration,
            2 => TaskType::FixedWork,
            _ => TaskType::FixedUnits,
        }
    }
}

fn default_task_type() -> TaskType {
    TaskType::FixedUnits
}
/// Files saved before constraint types existed only had "start no earlier than" dates.
fn legacy_constraint_type() -> ConstraintType {
    ConstraintType::Snet
}
fn default_priority() -> u32 {
    500
}

/// A resource assigned to a task.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Assignment {
    pub res: u32,
    /// Work resources: share of their time (1.0 = 100 %). Material resources: the quantity.
    pub units: f64,
    /// Work in minutes (work resources only).
    pub work: i64,
}

impl Assignment {
    pub fn new(res: u32, units: f64, work: i64) -> Assignment {
        Assignment { res, units, work }
    }
}

/// Assignments, also from files that only listed resource ids (their work is filled in later).
fn de_assignments<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Assignment>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Uid(u32),
        Full(Assignment),
    }
    let v: Vec<Repr> = Vec::deserialize(d)?;
    Ok(v.into_iter()
        .map(|a| match a {
            Repr::Uid(u) => Assignment { res: u, units: 1.0, work: -1 },
            Repr::Full(x) => x,
        })
        .collect())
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
    #[serde(default = "legacy_constraint_type")]
    pub constraint_type: ConstraintType,
    /// Constraint date (for the constraint types that have one).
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
    /// Task calendar.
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
    /// Values of the project's custom fields, by field index (see `Project::custom_fields`).
    #[serde(default)]
    pub custom: Vec<String>,

    // ---- computed by the scheduler ----
    #[serde(skip)]
    pub start: NaiveDateTime,
    #[serde(skip)]
    pub finish: NaiveDateTime,
    #[serde(skip)]
    pub late_start: NaiveDateTime,
    #[serde(skip)]
    pub late_finish: NaiveDateTime,
    #[serde(skip)]
    pub summary: bool,
    #[serde(skip)]
    pub critical: bool,
    /// Total slack in working minutes.
    #[serde(skip)]
    pub slack: i64,
    #[serde(skip)]
    pub overallocated: bool,
    /// The task's own type, duration and % complete from before it became a summary task (whose
    /// values the scheduler rolls up from its subtasks), for when it is a normal task again.
    #[serde(skip)]
    pub own: Option<OwnValues>,
}

/// What a summary task keeps of its own (see `Task::own`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnValues {
    pub task_type: TaskType,
    pub duration: i64,
    pub percent: u8,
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
            constraint_type: ConstraintType::Asap,
            constraint: None,
            deadline: None,
            percent: 0,
            actual_start: None,
            actual_finish: None,
            milestone: false,
            preds: vec![],
            assignments: vec![],
            task_type: TaskType::FixedUnits,
            effort_driven: false,
            calendar: None,
            ignore_resource_calendar: false,
            priority: 500,
            notes: String::new(),
            collapsed: false,
            baseline: None,
            custom: vec![],
            start: NaiveDateTime::default(),
            finish: NaiveDateTime::default(),
            late_start: NaiveDateTime::default(),
            late_finish: NaiveDateTime::default(),
            summary: false,
            critical: false,
            slack: 0,
            overallocated: false,
            own: None,
        }
    }
    pub fn is_milestone(&self) -> bool {
        !self.summary && (self.milestone || self.duration == 0)
    }
    /// The constraint in effect (a dated constraint without a date counts as ASAP).
    pub fn constraint_kind(&self) -> ConstraintType {
        if self.constraint_type.needs_date() && self.constraint.is_none() {
            ConstraintType::Asap
        } else {
            self.constraint_type
        }
    }
    pub fn deadline_missed(&self) -> bool {
        self.deadline.is_some_and(|d| self.finish > d)
    }
    /// Resource uids, in assignment order.
    pub fn resource_uids(&self) -> impl Iterator<Item = u32> + '_ {
        self.assignments.iter().map(|a| a.res)
    }
    pub fn has_resource(&self, uid: u32) -> bool {
        self.assignments.iter().any(|a| a.res == uid)
    }
    /// Actual duration (the completed share of the duration).
    pub fn actual_duration(&self) -> i64 {
        (self.duration as f64 * self.percent.min(100) as f64 / 100.0).round() as i64
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash)]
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
    /// The resource's own calendar (based on a base calendar). `None` = the project calendar.
    #[serde(default)]
    pub calendar: Option<u32>,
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
            calendar: None,
            overallocated: false,
        }
    }
}

fn one() -> u32 {
    1
}
fn default_mpd() -> i64 {
    DAY_MIN
}
fn default_mpw() -> i64 {
    WEEK_MIN
}
fn default_dpm() -> i64 {
    20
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
    /// Working-time calendars: base calendars and resource calendars.
    #[serde(default)]
    pub calendars: Vec<WorkCalendar>,
    /// The project calendar.
    #[serde(default = "one")]
    pub calendar_uid: u32,
    /// "Hours per day", "hours per week" and "days per month", as minutes and days. They say
    /// how long a day, week or month of duration is.
    #[serde(default = "default_mpd")]
    pub minutes_per_day: i64,
    #[serde(default = "default_mpw")]
    pub minutes_per_week: i64,
    #[serde(default = "default_dpm")]
    pub days_per_month: i64,
    /// Days off, from files saved before calendars existed (moved into the project calendar
    /// on load).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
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

impl CustomField {
    /// Microsoft Project's name for the field ("Finish3"), or what the file called it.
    pub fn kind_name(&self) -> String {
        let by_id = if self.field_id >> 16 == 0x0B40 { task_field_name((self.field_id & 0xFFFF) as u16) } else { None };
        by_id.unwrap_or_else(|| self.field.clone())
    }

    /// What the field holds, from its Microsoft Project name (Text or Number when unknown).
    pub fn kind(&self) -> CustomKind {
        CustomKind::of_field(&self.kind_name()).unwrap_or(if self.numeric { CustomKind::Number } else { CustomKind::Text })
    }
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

    /// A value typed into custom column `k`, as the column keeps it, or why the column can't
    /// hold it. Numbers, costs, dates and durations are read the way their own columns read them.
    pub fn custom_input(&self, k: usize, text: &str) -> Result<String, &'static str> {
        let Some(f) = self.custom_fields.get(k) else { return Ok(text.to_string()) };
        let t = text.trim();
        if t.is_empty() {
            return Ok(String::new());
        }
        match f.kind() {
            CustomKind::Text => Ok(text.to_string()),
            CustomKind::Number => t.trim_end_matches('%').trim().replace(',', ".").parse::<f64>().map(fmt_custom_number).map_err(|_| "This column holds numbers. Enter a number."),
            CustomKind::Cost => {
                let t = t.trim_start_matches(self.currency.as_str()).trim_start_matches('$').trim();
                t.replace(',', "").parse::<f64>().map(fmt_custom_number).map_err(|_| "This column holds amounts of money. Enter a number.")
            }
            CustomKind::Date => {
                let (d, time) = parse_datetime(t).ok_or("This column holds dates. Enter a date like 2026-12-07 or 7 Dec 2026.")?;
                let cal = self.calendar();
                // a date alone means the start of the working day (the end of it for a FinishN field)
                let finish = f.kind_name().starts_with("Finish");
                let at = time.map(|tm| d.and_time(tm)).unwrap_or_else(|| if finish { cal.day_end(d) } else { cal.day_start(d) });
                Ok(fmt_custom_date(at))
            }
            CustomKind::Duration => self.parse_dur(t).map(|m| fmt_custom_duration(m, self.minutes_per_day)).ok_or("This column holds durations. Enter one like 3 days or 4h."),
            CustomKind::Flag => {
                if flag_is_set(t) {
                    Ok(FLAG_YES.to_string())
                } else if matches!(t.to_ascii_lowercase().as_str(), "no" | "n" | "0" | "false" | "off") {
                    Ok(String::new())
                } else {
                    Err("This column is Yes or No.")
                }
            }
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
        _ => typed_field_name(id),
    }
}

/// The field id (low 16 bits) for a custom task field name such as "Text2".
pub fn task_field_id(name: &str) -> Option<u16> {
    (0..400u16).find(|&id| task_field_name(id).is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))
}

/// What a custom task field holds. Microsoft Project's name for the field says it: "Text3",
/// "Number2", "Cost1", "Date4", "Start2" and "Finish2" (dates), "Duration5" or "Flag7".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CustomKind {
    Text,
    Number,
    Cost,
    Date,
    Duration,
    Flag,
}

impl CustomKind {
    /// The kind of a field named like "Text3", "Start2" or "Flag10".
    pub fn of_field(field: &str) -> Option<CustomKind> {
        let base = field.trim().trim_end_matches(|c: char| c.is_ascii_digit()).to_ascii_lowercase();
        Some(match base.as_str() {
            "text" => CustomKind::Text,
            "number" => CustomKind::Number,
            "cost" => CustomKind::Cost,
            "date" | "start" | "finish" => CustomKind::Date,
            "duration" => CustomKind::Duration,
            "flag" => CustomKind::Flag,
            _ => return None,
        })
    }
}

/// The custom task fields Microsoft Project has besides Text and Number, by field id (low 16
/// bits): Cost1-10, Date1-10, Start1-10, Finish1-10, Duration1-10 and Flag1-20.
fn typed_field_name(id: u16) -> Option<String> {
    const COST: [u16; 10] = [106, 107, 108, 258, 259, 260, 261, 262, 263, 264];
    const START: [u16; 10] = [52, 55, 58, 61, 64, 282, 284, 286, 288, 290];
    const FINISH: [u16; 10] = [53, 56, 59, 62, 65, 283, 285, 287, 289, 291];
    const DURATION: [u16; 10] = [103, 104, 105, 275, 276, 277, 278, 279, 280, 281];
    let pos = |list: &[u16]| list.iter().position(|&x| x == id).map(|k| k + 1);
    if let Some(n) = pos(&COST) {
        return Some(format!("Cost{n}"));
    }
    if let Some(n) = pos(&START) {
        return Some(format!("Start{n}"));
    }
    if let Some(n) = pos(&FINISH) {
        return Some(format!("Finish{n}"));
    }
    if let Some(n) = pos(&DURATION) {
        return Some(format!("Duration{n}"));
    }
    match id {
        265..=274 => Some(format!("Date{}", id - 264)),
        72..=81 => Some(format!("Flag{}", id - 71)),
        292..=301 => Some(format!("Flag{}", id - 281)),
        _ => None,
    }
}

/// The field id (low 16 bits) that keeps the time unit of custom field DurationN, which a .mpp
/// file stores beside the duration itself.
pub fn duration_units_field(id: u16) -> Option<u16> {
    match id {
        103..=105 => Some(id + 80),
        275..=281 => Some(id + 62),
        _ => None,
    }
}

/// A custom date as a column keeps it ("2026-12-07 13:30").
pub fn fmt_custom_date(d: NaiveDateTime) -> String {
    d.format("%Y-%m-%d %H:%M").to_string()
}

/// A custom duration as a column keeps it: in days when that is exact, else in hours or minutes,
/// so that reading it back gives the same number of minutes.
pub fn fmt_custom_duration(min: i64, mpd: i64) -> String {
    let mpd = mpd.max(1);
    // i128 so a huge duration can't overflow
    let exact = |unit: i64| (min as i128 * 100) % unit as i128 == 0;
    if exact(mpd) {
        fmt_duration_in(min, mpd)
    } else if exact(60) {
        let h = min as f64 / 60.0;
        format!("{} {}", fmt_num(h), if h == 1.0 { "hr" } else { "hrs" })
    } else {
        format!("{min} mins")
    }
}

/// The unit Microsoft Project shows a custom duration in, as its files code units (7 days,
/// 5 hours, 3 minutes): the one `fmt_custom_duration` uses.
pub fn duration_unit(min: i64, mpd: i64) -> u16 {
    let min = min as i128 * 100;
    if min % mpd.max(1) as i128 == 0 {
        7
    } else if min % 60 == 0 {
        5
    } else {
        3
    }
}

/// A custom flag that is set, as a column keeps it (one that isn't set is empty).
pub const FLAG_YES: &str = "Yes";

/// Whether a flag typed or read as `s` is set ("Yes", "1", "true", "x" ...).
pub fn flag_is_set(s: &str) -> bool {
    matches!(s.trim().to_ascii_lowercase().as_str(), "yes" | "y" | "1" | "-1" | "true" | "x" | "✓" | "on")
}

/// Number shown the way a custom number field is shown: up to two decimals.
pub fn fmt_custom_number(v: f64) -> String {
    let s = format!("{:.2}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn is_weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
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

/// Duration in days of `mpd` working minutes.
pub fn fmt_duration_in(min: i64, mpd: i64) -> String {
    let d = min as f64 / mpd.max(1) as f64;
    if d == 1.0 {
        "1 day".into()
    } else {
        format!("{} days", fmt_num(d))
    }
}

pub fn fmt_lag_in(min: i64, mpd: i64, mpw: i64) -> String {
    if min == 0 {
        return String::new();
    }
    let sign = if min > 0 { "+" } else { "-" };
    let a = min.saturating_abs();
    let mpd = mpd.max(1);
    if mpw > 0 && a % mpw == 0 {
        let w = a / mpw;
        format!("{sign}{} {}", w, if w == 1 { "wk" } else { "wks" })
    } else if a % mpd == 0 || a >= mpd {
        let d = a as f64 / mpd as f64;
        format!("{sign}{} {}", fmt_num(d), if d == 1.0 { "day" } else { "days" })
    } else {
        format!("{sign}{} hrs", fmt_num(a as f64 / 60.0))
    }
}

/// Parse "3", "3d", "2.5 days", "4h", "2w", "1mo", "30m" with the given day, week and month
/// lengths. Default unit: days.
pub fn parse_duration_in(s: &str, mpd: i64, mpw: i64, dpm: i64) -> Option<i64> {
    let s = s.trim().trim_end_matches('?').trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    let num_end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',' || c == '-' || c == '+'))
        .unwrap_or(s.len());
    let num: f64 = s[..num_end].replace(',', ".").trim().parse().ok()?;
    let unit = s[num_end..].trim();
    // Turkish units ("dk" minutes, "hafta" weeks) come before the English ones they start like
    let per = if unit.starts_with("dk") {
        1.0
    } else if unit.starts_with("haf") {
        mpw as f64
    } else if unit.is_empty() || unit.starts_with('d') || unit.starts_with('g') {
        mpd as f64
    } else if unit.starts_with("mo") || unit.starts_with("ay") {
        (mpd * dpm) as f64
    } else if unit.starts_with('m') {
        1.0
    } else if unit.starts_with('h') || unit.starts_with('s') {
        60.0
    } else if unit.starts_with('w') {
        mpw as f64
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
/// Date and time, for actual dates and constraints where the hour matters.
pub fn fmt_datetime(dt: NaiveDateTime) -> String {
    dt.format("%a %d %b %Y %H:%M").to_string()
}

/// Dates PlanDeck works with; Microsoft Project itself takes 1984 to 2149. A date far outside
/// (from a damaged file or a made-up share link) would overflow the date arithmetic.
pub fn date_in_range(d: NaiveDate) -> bool {
    (1900..=2200).contains(&d.year())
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
            return Some(two_digit_year(d));
        }
    }
    // try ISO datetime ("2026-12-07T08:00:00", "2026-12-07 08:00"), but not a date followed by
    // words ("2026-11-30 outage report"); `get` keeps a non-ASCII character from being cut
    if let (Some(day), Some(rest)) = (s.get(..10), s.get(10..)) {
        let time_follows = rest.starts_with('T') || rest.trim_start().starts_with(|c: char| c.is_ascii_digit());
        if time_follows {
            if let Ok(d) = NaiveDate::parse_from_str(day, "%Y-%m-%d") {
                return Some(d);
            }
        }
    }
    None
}

/// `%Y` also takes a year of one or two digits ("12/5/25"): read it the way `%y` does, as
/// 2000–2069 or 1970–1999, not as the year 25.
fn two_digit_year(d: NaiveDate) -> NaiveDate {
    match d.year() {
        y @ 0..=69 => d.with_year(2000 + y).unwrap_or(d),
        y @ 70..=99 => d.with_year(1900 + y).unwrap_or(d),
        _ => d,
    }
}

/// A date with an optional time ("2026-12-07 13:30", "Mon 07 Dec 2026 13:30"). Without a time
/// the result has none (`None` in the second place).
pub fn parse_datetime(s: &str) -> Option<(NaiveDate, Option<chrono::NaiveTime>)> {
    let s = s.trim();
    if let Some((d, t)) = s.rsplit_once(' ') {
        if let Ok(time) = chrono::NaiveTime::parse_from_str(t.trim(), "%H:%M") {
            if let Some(date) = parse_date(d) {
                return Some((date, Some(time)));
            }
        }
    }
    if let Some((d, t)) = s.split_once('T') {
        if let Some(date) = parse_date(d) {
            // the first five characters ("08:00" of "08:00:00"), never cutting one in half
            let hm = t.char_indices().nth(5).map_or(t, |(k, _)| &t[..k]);
            if let Ok(time) = chrono::NaiveTime::parse_from_str(hm, "%H:%M") {
                return Some((date, Some(time)));
            }
        }
    }
    parse_date(s).map(|d| (d, None))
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

/// Units as Microsoft Project shows them ("50%").
pub fn fmt_units(u: f64) -> String {
    format!("{}%", fmt_num((u * 1000.0).round() / 10.0))
}

/// Work in hours ("16 hrs").
pub fn fmt_work(min: i64) -> String {
    format!("{} hrs", fmt_num((min as f64 / 60.0 * 100.0).round() / 100.0))
}

/// Work like "16h", "2d", "90m" (hours by default).
pub fn parse_work(s: &str, mpd: i64, mpw: i64, dpm: i64) -> Option<i64> {
    let t = s.trim().to_lowercase();
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',' || c == ' ') {
        return t.replace(',', ".").trim().parse::<f64>().ok().map(|h| (h * 60.0).round() as i64);
    }
    parse_duration_in(&t, mpd, mpw, dpm)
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
            calendars: vec![WorkCalendar::standard(1)],
            calendar_uid: 1,
            minutes_per_day: DAY_MIN,
            minutes_per_week: WEEK_MIN,
            days_per_month: 20,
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

    /// Bring a project read from an older PlanDeck file up to date.
    pub fn after_load(&mut self) {
        if self.calendars.is_empty() {
            let mut c = WorkCalendar::standard(1);
            let mut days = std::mem::take(&mut self.holidays);
            days.sort();
            days.dedup();
            for d in days {
                c.exceptions.push(CalException { name: "Holiday".into(), from: d, to: d, periods: vec![] });
            }
            self.calendars.push(c);
            self.calendar_uid = 1;
        }
        self.holidays.clear();
        if !self.calendars.iter().any(|c| c.uid == self.calendar_uid) {
            self.calendar_uid = self.calendars.iter().find(|c| c.is_base()).unwrap_or(&self.calendars[0]).uid;
        }
        // the same limits as reading Project XML (a damaged file can hold anything)
        if !(60..=1440).contains(&self.minutes_per_day) {
            self.minutes_per_day = DAY_MIN;
        }
        if !(60..=10080).contains(&self.minutes_per_week) {
            self.minutes_per_week = self.minutes_per_day * 5;
        }
        if !(1..=31).contains(&self.days_per_month) {
            self.days_per_month = 20;
        }
        self.renumber_huge_uids();
        // lengths within what Project XML reading allows, so sums of them can't overflow
        let span = crate::xmlio::MAX_SPAN;
        for t in self.tasks.iter_mut() {
            t.duration = t.duration.clamp(-span, span);
            for l in t.preds.iter_mut() {
                l.lag = l.lag.clamp(-span, span);
            }
            for a in t.assignments.iter_mut() {
                a.work = a.work.clamp(-span, span);
            }
        }
        self.drop_dates_out_of_range();
        // custom dates, durations and flags kept as Project XML writes them ("PT8H0M0S",
        // "2026-12-07T08:00:00", "1"), as plans read from Project XML once held them
        for k in 0..self.custom_fields.len() {
            let kind = self.custom_fields[k].kind();
            if !matches!(kind, CustomKind::Date | CustomKind::Duration | CustomKind::Flag) {
                continue;
            }
            for row in 0..self.tasks.len() {
                let v = self.custom_value(row, k).trim().to_string();
                let fixed = match kind {
                    CustomKind::Duration if v.starts_with('P') => crate::xmlio::parse_iso_dur(&v).map(|m| fmt_custom_duration(m, self.minutes_per_day)),
                    _ => self.custom_input(k, &v).ok(),
                };
                if let Some(f) = fixed.filter(|f| *f != v) {
                    self.set_custom_value(row, k, f);
                }
            }
        }
        let kinds: HashMap<u32, ResKind> = self.resources.iter().map(|r| (r.uid, r.kind)).collect();
        for t in self.tasks.iter_mut() {
            for a in t.assignments.iter_mut() {
                if a.work < 0 {
                    a.work = if kinds.get(&a.res) == Some(&ResKind::Work) { (t.duration as f64 * a.units).round() as i64 } else { 0 };
                }
            }
        }
        self.schedule();
        // progress entered before actual dates were kept: the scheduled dates are the actual ones
        let mut fill = false;
        for t in self.tasks.iter_mut().filter(|t| !t.summary) {
            if t.percent > 0 && t.actual_start.is_none() {
                t.actual_start = Some(t.start);
                fill = true;
            }
            if t.percent >= 100 && t.actual_finish.is_none() {
                t.actual_finish = Some(t.finish);
                fill = true;
            }
        }
        if fill {
            self.schedule();
        }
    }

    // ---- durations in this project's units ----

    pub fn fmt_dur(&self, min: i64) -> String {
        fmt_duration_in(min, self.minutes_per_day)
    }
    pub fn parse_dur(&self, s: &str) -> Option<i64> {
        parse_duration_in(s, self.minutes_per_day, self.minutes_per_week, self.days_per_month)
    }
    pub fn fmt_lag(&self, min: i64) -> String {
        fmt_lag_in(min, self.minutes_per_day, self.minutes_per_week)
    }
    pub fn parse_work(&self, s: &str) -> Option<i64> {
        parse_work(s, self.minutes_per_day, self.minutes_per_week, self.days_per_month)
    }

    // ---- calendars ----

    /// The project calendar.
    pub fn calendar(&self) -> Cal {
        Cal::resolve(&self.calendars, self.calendar_uid)
    }
    pub fn cal(&self, uid: u32) -> Cal {
        Cal::resolve(&self.calendars, uid)
    }
    pub fn calendar_by_uid(&self, uid: u32) -> Option<&WorkCalendar> {
        self.calendars.iter().find(|c| c.uid == uid)
    }
    pub fn alloc_cal_uid(&self) -> u32 {
        self.calendars.iter().map(|c| c.uid).max().unwrap_or(0) + 1
    }
    /// The calendar a task's own dates are measured in: its task calendar, or the project calendar.
    pub fn task_calendar(&self, t: &Task) -> Cal {
        match t.calendar.filter(|u| self.calendar_by_uid(*u).is_some()) {
            Some(u) => self.cal(u),
            None => self.calendar(),
        }
    }
    /// The resource's calendar, creating one based on the project calendar if it has none yet.
    pub fn ensure_resource_calendar(&mut self, res_uid: u32) -> Option<u32> {
        let ri = self.resources.iter().position(|r| r.uid == res_uid)?;
        if let Some(c) = self.resources[ri].calendar.filter(|u| self.calendar_by_uid(*u).is_some()) {
            return Some(c);
        }
        let uid = self.alloc_cal_uid();
        let name = self.resources[ri].name.clone();
        self.calendars.push(WorkCalendar::derived(uid, &name, self.calendar_uid));
        self.resources[ri].calendar = Some(uid);
        Some(uid)
    }

    // ---- uids and outline ----

    /// Gives tasks and resources with a UID above [`UID_LIMIT`] new ones (and fixes the
    /// links and assignments to them), so counting up from the largest can't run out.
    fn renumber_huge_uids(&mut self) {
        if self.tasks.iter().any(|t| t.uid > UID_LIMIT) {
            let mut next = self.tasks.iter().map(|t| t.uid).filter(|u| *u <= UID_LIMIT).max().unwrap_or(0);
            let mut map: HashMap<u32, u32> = HashMap::new();
            for t in self.tasks.iter_mut().filter(|t| t.uid > UID_LIMIT) {
                next += 1;
                map.insert(t.uid, next);
                t.uid = next;
            }
            for l in self.tasks.iter_mut().flat_map(|t| t.preds.iter_mut()) {
                if let Some(&n) = map.get(&l.pred) {
                    l.pred = n;
                }
            }
        }
        if self.resources.iter().any(|r| r.uid > UID_LIMIT) {
            let mut next = self.resources.iter().map(|r| r.uid).filter(|u| *u <= UID_LIMIT).max().unwrap_or(0);
            let mut map: HashMap<u32, u32> = HashMap::new();
            for r in self.resources.iter_mut().filter(|r| r.uid > UID_LIMIT) {
                next += 1;
                map.insert(r.uid, next);
                r.uid = next;
            }
            for a in self.tasks.iter_mut().flat_map(|t| t.assignments.iter_mut()) {
                if let Some(&n) = map.get(&a.res) {
                    a.res = n;
                }
            }
        }
        let next_task = self.tasks.iter().map(|t| t.uid + 1).max().unwrap_or(1);
        self.next_uid = self.next_uid.clamp(next_task, UID_LIMIT + 1);
        let next_res = self.resources.iter().map(|r| r.uid + 1).max().unwrap_or(1);
        self.next_res_uid = self.next_res_uid.clamp(next_res, UID_LIMIT + 1);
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
    fn res_kind(&self, uid: u32) -> ResKind {
        self.res_by_uid(uid).map(|r| r.kind).unwrap_or(ResKind::Work)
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

    /// Would adding link pred -> succ create a loop? Summaries count as the scheduler sees them:
    /// their subtasks start after them and they finish after their subtasks, so "A (in Phase)
    /// after Review, Review after Phase" is a loop too.
    pub fn creates_cycle(&self, pred_uid: u32, succ_uid: u32) -> bool {
        self.cycle_check(pred_uid, succ_uid, true)
    }

    /// Like `creates_cycle`, but following only the links themselves (and a task's own summary).
    /// `drop_direct_cycles` gives the same answers for a whole plan at once.
    #[cfg(test)]
    pub fn creates_direct_cycle(&self, pred_uid: u32, succ_uid: u32) -> bool {
        self.cycle_check(pred_uid, succ_uid, false)
    }

    /// Remove the links that form loops, so a plan opens with the links Microsoft Project kept.
    /// Links are checked in task order, each against the links kept so far and those not yet
    /// checked; a link goes when its successor already leads back to its predecessor, or when it
    /// joins a task to one of its own summary tasks. The same as asking `creates_direct_cycle`
    /// about each link in turn, without rebuilding the whole graph for every link.
    pub fn drop_direct_cycles(&mut self) {
        // one node per task UID (and per UID a link names)
        let mut node: HashMap<u32, usize> = HashMap::new();
        for t in &self.tasks {
            let k = node.len();
            node.entry(t.uid).or_insert(k);
        }
        for t in &self.tasks {
            for l in &t.preds {
                let k = node.len();
                node.entry(l.pred).or_insert(k);
            }
        }
        let nn = node.len();
        // every link, as (predecessor node, successor node); out[v] lists the links leaving v
        let mut links: Vec<(usize, usize)> = vec![];
        let mut first_link = Vec::with_capacity(self.tasks.len() + 1);
        let mut out: Vec<Vec<usize>> = vec![vec![]; nn];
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

        // a link joining a task and one of its summary tasks (by the first task with each UID)
        let parents = self.parents();
        let mut first_idx: HashMap<u32, usize> = HashMap::new();
        for (i, t) in self.tasks.iter().enumerate() {
            first_idx.entry(t.uid).or_insert(i);
        }
        let is_ancestor = |anc: u32, uid: u32| -> bool {
            let Some(&i) = first_idx.get(&uid) else { return false };
            let mut j = parents[i];
            while let Some(p) = j {
                if self.tasks[p].uid == anc {
                    return true;
                }
                j = parents[p];
            }
            false
        };

        // Within a loop of links, which link goes depends on the order they are checked in, so
        // there the links are followed one by one. A path between two tasks that aren't in the
        // same loop doesn't exist, so the search stays inside the successor's loop.
        let mut alive = vec![true; links.len()];
        let mut seen = vec![0u32; nn];
        let mut mark = 0u32;
        let mut stack = vec![];
        let mut drop = vec![false; links.len()];
        for k in 0..self.tasks.len() {
            let (lo, hi) = (first_link[k], first_link[k + 1]);
            for a in &mut alive[lo..hi] {
                *a = false;
            }
            let su = self.tasks[k].uid;
            for li in lo..hi {
                let (a, b) = links[li];
                let pred = self.tasks[k].preds[li - lo].pred;
                let mut cycle = pred == su || is_ancestor(pred, su) || is_ancestor(su, pred);
                if !cycle && comp[a] == comp[b] {
                    // does the successor already lead to the predecessor?
                    mark += 1;
                    stack.clear();
                    stack.push(b);
                    seen[b] = mark;
                    while let Some(v) = stack.pop() {
                        if v == a {
                            cycle = true;
                            break;
                        }
                        for &e in &out[v] {
                            let w = links[e].1;
                            if alive[e] && comp[w] == comp[b] && seen[w] != mark {
                                seen[w] = mark;
                                stack.push(w);
                            }
                        }
                    }
                }
                drop[li] = cycle;
                alive[li] = !cycle;
            }
        }
        for (k, t) in self.tasks.iter_mut().enumerate() {
            let lo = first_link[k];
            let mut li = lo;
            t.preds.retain(|_| {
                li += 1;
                !drop[li - 1]
            });
        }
    }

    fn cycle_check(&self, pred_uid: u32, succ_uid: u32, through_summaries: bool) -> bool {
        if pred_uid == succ_uid {
            return true;
        }
        let parents = self.parents();
        // a task linked to its own ancestor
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
        // what comes after what: each task's start and finish (0 and 1), a link from the
        // predecessor's finish to the successor's start, and with summaries their start before
        // their subtasks' starts and their subtasks' finishes before their finish
        let mut next: HashMap<(u32, u8), Vec<(u32, u8)>> = HashMap::new();
        for (i, t) in self.tasks.iter().enumerate() {
            next.entry((t.uid, 0)).or_default().push((t.uid, 1));
            for l in &t.preds {
                next.entry((l.pred, 1)).or_default().push((t.uid, 0));
            }
            if let (true, Some(p)) = (through_summaries, parents[i]) {
                let pu = self.tasks[p].uid;
                next.entry((pu, 0)).or_default().push((t.uid, 0));
                next.entry((t.uid, 1)).or_default().push((pu, 1));
            }
        }
        // the new link loops if its successor already leads to its predecessor
        let mut stack = vec![(succ_uid, 0u8)];
        let mut seen = HashSet::new();
        while let Some(n) = stack.pop() {
            if n.0 == pred_uid {
                return true;
            }
            if !seen.insert(n) {
                continue;
            }
            if let Some(v) = next.get(&n) {
                stack.extend(v.iter().copied());
            }
        }
        false
    }

    // ---- cost and work ----

    pub fn task_cost(&self, t: &Task) -> f64 {
        t.assignments
            .iter()
            .filter_map(|a| self.res_by_uid(a.res).map(|r| (a, r)))
            .map(|(a, r)| match r.kind {
                ResKind::Work => r.rate * a.work as f64 / 60.0 + r.cost_per_use,
                ResKind::Material => r.rate * a.units + r.cost_per_use,
                ResKind::Cost => r.rate + r.cost_per_use,
            })
            .sum()
    }
    /// Work in minutes (work resources only).
    pub fn task_work(&self, t: &Task) -> i64 {
        t.assignments.iter().filter(|a| self.res_kind(a.res) == ResKind::Work).map(|a| a.work).sum()
    }
    pub fn task_work_hours(&self, t: &Task) -> f64 {
        self.task_work(t) as f64 / 60.0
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

    /// Clear or drop dates a damaged file or link may hold outside `date_in_range`.
    fn drop_dates_out_of_range(&mut self) {
        let ok = |d: &NaiveDateTime| date_in_range(d.date());
        if !date_in_range(self.start) {
            self.start = self.start.clamp(NaiveDate::from_ymd_opt(1900, 1, 1).unwrap(), NaiveDate::from_ymd_opt(2200, 12, 31).unwrap());
        }
        self.status_date = self.status_date.filter(|d| date_in_range(*d));
        self.holidays.retain(|d| date_in_range(*d));
        for c in self.calendars.iter_mut() {
            c.exceptions.retain(|e| date_in_range(e.from) && date_in_range(e.to));
        }
        for t in self.tasks.iter_mut() {
            for v in [&mut t.manual_start, &mut t.constraint, &mut t.deadline, &mut t.actual_start, &mut t.actual_finish] {
                *v = v.filter(ok);
            }
            t.baseline = t.baseline.filter(|(a, b)| ok(a) && ok(b));
        }
    }

    pub fn finish_date(&self) -> NaiveDateTime {
        self.tasks
            .iter()
            .map(|t| t.finish)
            .max()
            .unwrap_or_else(|| self.calendar().day_end(self.start))
    }
    pub fn start_moment(&self) -> NaiveDateTime {
        let first = self.calendar().next_start(self.start.and_hms_opt(0, 0, 0).unwrap());
        self.tasks.iter().map(|t| t.start).min().unwrap_or(first).min(first)
    }

    // ---- edits that follow Microsoft Project's rules ----

    /// Set a task's duration. Work or units follow, depending on the task type.
    pub fn set_duration(&mut self, i: usize, d: i64) {
        let kinds: HashMap<u32, ResKind> = self.resources.iter().map(|r| (r.uid, r.kind)).collect();
        let d = d.max(0);
        // a finished task keeps its actual start and finishes when the new duration says
        if let (Some(s), Some(_)) = (self.tasks[i].actual_start, self.tasks[i].actual_finish) {
            let cal = self.task_calendar(&self.tasks[i]);
            self.tasks[i].actual_finish = Some(cal.add(s, d));
        }
        let t = &mut self.tasks[i];
        t.duration = d;
        t.milestone = d == 0;
        for a in t.assignments.iter_mut().filter(|a| kinds.get(&a.res).copied().unwrap_or(ResKind::Work) == ResKind::Work) {
            if t.task_type == TaskType::FixedWork && d > 0 && a.work > 0 {
                a.units = a.work as f64 / d as f64;
            } else {
                a.work = (d as f64 * a.units).round() as i64;
            }
        }
    }

    /// Replace a task's assignments with these (resource, units) pairs. Work of assignments
    /// that stay is kept; for an effort-driven task the total work stays the same and is shared
    /// out again, which shortens or lengthens the task (or changes units for fixed duration).
    pub fn set_assignments(&mut self, i: usize, new: &[(u32, f64)]) {
        let kinds: HashMap<u32, ResKind> = self.resources.iter().map(|r| (r.uid, r.kind)).collect();
        let is_work = |u: u32| kinds.get(&u).copied().unwrap_or(ResKind::Work) == ResKind::Work;
        let t = &mut self.tasks[i];
        let dur = t.duration;
        let old = std::mem::take(&mut t.assignments);
        let old_total: i64 = old.iter().filter(|a| is_work(a.res)).map(|a| a.work).sum();
        let old_work_res: HashSet<u32> = old.iter().filter(|a| is_work(a.res)).map(|a| a.res).collect();
        let mut out: Vec<Assignment> = vec![];
        for &(r, u) in new {
            if out.iter().any(|a| a.res == r) {
                continue;
            }
            let work = if !is_work(r) {
                0
            } else {
                match old.iter().find(|a| a.res == r) {
                    Some(a) if (a.units - u).abs() < 1e-9 => a.work,
                    _ => (dur as f64 * u).round() as i64,
                }
            };
            out.push(Assignment { res: r, units: u, work });
        }
        let new_work_res: HashSet<u32> = out.iter().filter(|a| is_work(a.res)).map(|a| a.res).collect();
        let sum_units: f64 = out.iter().filter(|a| is_work(a.res)).map(|a| a.units).sum();
        if t.effort_driven && old_total > 0 && !old_work_res.is_empty() && new_work_res != old_work_res && sum_units > 0.0 {
            if t.task_type == TaskType::FixedDuration {
                for a in out.iter_mut().filter(|a| is_work(a.res)) {
                    a.work = (old_total as f64 * a.units / sum_units).round() as i64;
                    if dur > 0 {
                        a.units = a.work as f64 / dur as f64;
                    }
                }
            } else {
                let nd = (old_total as f64 / sum_units).round() as i64;
                t.duration = nd;
                for a in out.iter_mut().filter(|a| is_work(a.res)) {
                    a.work = (nd as f64 * a.units).round() as i64;
                }
            }
        }
        t.assignments = out;
    }

    /// Change the units of one assignment. For fixed duration tasks the work follows; otherwise
    /// the work stays and the duration follows.
    pub fn set_assignment_units(&mut self, i: usize, k: usize, units: f64) {
        let is_work = self.tasks[i].assignments.get(k).map(|a| self.res_kind(a.res) == ResKind::Work).unwrap_or(false);
        let t = &mut self.tasks[i];
        let Some(a) = t.assignments.get_mut(k) else { return };
        a.units = units.max(0.0);
        if !is_work {
            return;
        }
        if t.task_type == TaskType::FixedDuration || a.work == 0 {
            a.work = (t.duration as f64 * a.units).round() as i64;
        } else {
            self.duration_from_work(i);
        }
    }

    /// Change the work of one assignment. For fixed duration tasks the units follow; otherwise
    /// the duration follows.
    pub fn set_assignment_work(&mut self, i: usize, k: usize, work: i64) {
        let t = &mut self.tasks[i];
        let Some(a) = t.assignments.get_mut(k) else { return };
        a.work = work.max(0);
        if t.task_type == TaskType::FixedDuration {
            if t.duration > 0 {
                a.units = a.work as f64 / t.duration as f64;
            }
        } else {
            self.duration_from_work(i);
        }
    }

    /// Duration = the longest work / units of the task's work assignments.
    fn duration_from_work(&mut self, i: usize) {
        let kinds: HashMap<u32, ResKind> = self.resources.iter().map(|r| (r.uid, r.kind)).collect();
        let t = &mut self.tasks[i];
        let d = t
            .assignments
            .iter()
            .filter(|a| kinds.get(&a.res).copied().unwrap_or(ResKind::Work) == ResKind::Work && a.units > 0.0)
            .map(|a| (a.work as f64 / a.units).round() as i64)
            .max();
        if let Some(d) = d {
            t.duration = d;
            t.milestone = d == 0;
        }
    }

    /// Set % complete. As in Microsoft Project, progress gives the task an actual start (its
    /// scheduled start), 100 % an actual finish, and 0 % clears both.
    pub fn set_percent(&mut self, i: usize, pct: u8) {
        let t = &mut self.tasks[i];
        if t.summary {
            return;
        }
        let pct = pct.min(100);
        t.percent = pct;
        if pct == 0 {
            t.actual_start = None;
            t.actual_finish = None;
            return;
        }
        if t.actual_start.is_none() {
            t.actual_start = Some(t.start);
        }
        if pct >= 100 {
            if t.actual_finish.is_none() {
                t.actual_finish = Some(t.finish);
            }
        } else {
            t.actual_finish = None;
        }
    }

    /// Set or clear the actual start.
    pub fn set_actual_start(&mut self, i: usize, v: Option<NaiveDateTime>) {
        let t = &mut self.tasks[i];
        t.actual_start = v;
        if v.is_none() {
            t.actual_finish = None;
            t.percent = 0;
        }
    }

    /// Set or clear the actual finish. Setting it completes the task and makes its duration
    /// the working time from the actual start to the actual finish.
    pub fn set_actual_finish(&mut self, i: usize, v: Option<NaiveDateTime>) {
        match v {
            Some(f) => {
                let cal = self.task_calendar(&self.tasks[i]);
                let s = self.tasks[i].actual_start.unwrap_or(self.tasks[i].start).min(f);
                let d = cal.work_between(s, f).max(0);
                self.tasks[i].actual_start = Some(s);
                if !self.tasks[i].milestone || d > 0 {
                    self.set_duration(i, d);
                }
                let t = &mut self.tasks[i];
                t.actual_finish = Some(f);
                t.percent = 100;
            }
            None => {
                let t = &mut self.tasks[i];
                t.actual_finish = None;
                t.percent = t.percent.min(99);
            }
        }
    }

    /// Typing a start date: a manually scheduled task moves there; an automatic one gets a
    /// "start no earlier than" constraint, as in Microsoft Project.
    pub fn set_start(&mut self, i: usize, dt: NaiveDateTime) {
        let t = &mut self.tasks[i];
        if t.mode == TaskMode::Manual {
            t.manual_start = Some(dt);
        } else {
            t.constraint_type = ConstraintType::Snet;
            t.constraint = Some(dt);
        }
    }

    pub fn set_constraint(&mut self, i: usize, kind: ConstraintType, date: Option<NaiveDateTime>) {
        let t = &mut self.tasks[i];
        t.constraint_type = kind;
        t.constraint = if kind.needs_date() { date } else { None };
    }

    // -----------------------------------------------------------------------
    // Scheduling
    // -----------------------------------------------------------------------

    pub fn schedule(&mut self) {
        let n = self.tasks.len();
        for i in 0..n {
            let summary = i + 1 < n && self.tasks[i + 1].level > self.tasks[i].level;
            let t = &mut self.tasks[i];
            t.summary = summary;
            if summary {
                // the rollups below replace the task's own values: keep those for later
                if t.own.is_none() {
                    t.own = Some(OwnValues { task_type: t.task_type, duration: t.duration, percent: t.percent });
                }
                // Project treats every summary task as fixed duration
                t.task_type = TaskType::FixedDuration;
            } else if let Some(o) = t.own.take() {
                t.task_type = o.task_type;
                t.duration = o.duration;
                t.percent = o.percent;
            }
        }
        let mut plan = Plan::new(self);
        plan.run();
        let Plan { start, finish, ls, lf, slack, cycle, .. } = plan;
        self.cycle_warning = cycle;
        let proj_cal = self.calendar();
        for i in 0..n {
            let t = &mut self.tasks[i];
            t.start = start[i];
            t.finish = finish[i];
            t.late_start = ls[i];
            t.late_finish = lf[i];
            if t.summary {
                t.duration = proj_cal.work_between(start[i], finish[i]).max(0);
            } else {
                t.slack = slack[i];
                t.critical = slack[i] <= 0 && t.percent < 100;
            }
        }
        // summaries: critical if any child is critical, slack = min, % complete from the leaves
        for i in (0..n).rev() {
            if self.tasks[i].summary {
                let end = self.subtree_end(i);
                let mut crit = false;
                let mut sl = i64::MAX;
                let mut work_done = 0.0;
                let mut work_total = 0.0;
                let (mut leaves, mut pct_sum) = (0.0, 0.0);
                for j in i + 1..end {
                    if !self.tasks[j].summary {
                        crit |= self.tasks[j].critical;
                        sl = sl.min(self.tasks[j].slack);
                        // weighted by duration, so milestones count for nothing, as in Project
                        let d = self.tasks[j].duration.max(0) as f64;
                        work_total += d;
                        work_done += d * self.tasks[j].percent as f64 / 100.0;
                        leaves += 1.0;
                        pct_sum += self.tasks[j].percent as f64;
                    }
                }
                let t = &mut self.tasks[i];
                t.critical = crit;
                t.slack = if sl == i64::MAX { 0 } else { sl };
                t.percent = if work_total > 0.0 {
                    (work_done / work_total * 100.0).round() as u8
                } else if leaves > 0.0 {
                    // only milestones: their plain average
                    (pct_sum / leaves).round() as u8
                } else {
                    0
                };
            }
        }
        self.compute_overallocation();
    }

    fn compute_overallocation(&mut self) {
        for t in self.tasks.iter_mut() {
            t.overallocated = false;
        }
        let mut res_over: HashSet<u32> = HashSet::new();
        let mut per_res: HashMap<u32, Vec<(NaiveDateTime, NaiveDateTime, f64, usize)>> = HashMap::new();
        for (i, t) in self.tasks.iter().enumerate() {
            if t.summary || t.duration == 0 || t.finish <= t.start {
                continue;
            }
            for a in &t.assignments {
                per_res.entry(a.res).or_default().push((t.start, t.finish, a.units, i));
            }
        }
        let mut over_tasks: HashSet<usize> = HashSet::new();
        for (r, v) in per_res {
            let Some(res) = self.res_by_uid(r) else { continue };
            if res.kind != ResKind::Work {
                continue;
            }
            // sweep: sum the units of the assignments running at the same time
            let mut events: Vec<(NaiveDateTime, i32, f64, usize)> = vec![];
            for &(s, f, u, i) in &v {
                events.push((s, 1, u, i));
                events.push((f, -1, u, i));
            }
            events.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut active: Vec<(usize, f64)> = vec![];
            for (_, d, u, i) in events {
                if d > 0 {
                    active.push((i, u));
                    let load: f64 = active.iter().map(|x| x.1).sum();
                    if load > res.max_units + 1e-6 {
                        res_over.insert(r);
                        over_tasks.extend(active.iter().map(|x| x.0));
                    }
                } else if let Some(p) = active.iter().position(|x| x.0 == i) {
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

    /// After importing a file: tasks that start later in the file than this schedule explains
    /// (for example because the file's resources were leveled) keep their dates through a
    /// "start no earlier than" constraint, as Microsoft Project itself would set when such a
    /// task is moved by hand. Only tasks scheduled "as soon as possible" are touched.
    pub fn keep_file_starts(&mut self, file_starts: &HashMap<u32, NaiveDateTime>) {
        self.schedule();
        let mut changed = false;
        for t in self.tasks.iter_mut() {
            if t.summary || t.mode != TaskMode::Auto || t.actual_start.is_some() || t.constraint_kind() != ConstraintType::Asap {
                continue;
            }
            if let Some(&fs) = file_starts.get(&t.uid) {
                if fs > t.start + Duration::minutes(1) {
                    t.constraint_type = ConstraintType::Snet;
                    t.constraint = Some(fs);
                    changed = true;
                }
            }
        }
        if changed {
            self.schedule();
        }
    }

    pub fn set_baseline(&mut self) {
        for t in self.tasks.iter_mut() {
            t.baseline = Some((t.start, t.finish));
        }
    }

    /// Build "2FS+1 day, 3" style text using row IDs.
    pub fn pred_text(&self, t: &Task) -> String {
        self.pred_text_by(t, |uid| self.index_of_uid(uid))
    }

    /// Each UID's row, as `index_of_uid` finds it (the first task with that UID).
    pub fn rows_by_uid(&self) -> HashMap<u32, usize> {
        let mut rows = HashMap::with_capacity(self.tasks.len());
        for (i, t) in self.tasks.iter().enumerate() {
            rows.entry(t.uid).or_insert(i);
        }
        rows
    }

    /// `pred_text` for a list of tasks, with the rows from `rows_by_uid`.
    pub fn pred_text_in(&self, t: &Task, rows: &HashMap<u32, usize>) -> String {
        self.pred_text_by(t, |uid| rows.get(&uid).copied())
    }

    fn pred_text_by(&self, t: &Task, row_of: impl Fn(u32) -> Option<usize>) -> String {
        t.preds
            .iter()
            .filter_map(|l| {
                let idx = row_of(l.pred)?;
                let mut s = (idx + 1).to_string();
                if l.kind != LinkType::FS || l.lag != 0 {
                    s.push_str(l.kind.label());
                }
                s.push_str(&self.fmt_lag(l.lag));
                Some(s)
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Parse predecessor text for task `ti`. Returns error message on failure.
    pub fn parse_preds(&self, ti: usize, text: &str) -> Result<Vec<Link>, String> {
        let out = self.parse_links(ti, text)?;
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

    /// [`Self::parse_preds`] without the check for loops, which looks at the whole plan: a
    /// file read with many links checks them all at once with [`Self::drop_direct_cycles`].
    pub fn parse_links(&self, ti: usize, text: &str) -> Result<Vec<Link>, String> {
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
                let v = self.parse_dur(rest.trim_start_matches(['+', '-'])).ok_or_else(|| format!("Can't read the lag '{rest}'"))?;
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
            // as in Microsoft Project: a summary task's finish comes from its subtasks
            let is_summary = ti + 1 < self.tasks.len() && self.tasks[ti + 1].level > self.tasks[ti].level;
            if is_summary && matches!(kind, LinkType::FF | LinkType::SF) {
                return Err("A summary task can't have a finish-to-finish or start-to-finish predecessor".into());
            }
            out.push(Link { pred: pred_uid, kind, lag });
        }
        Ok(out)
    }

    /// Resource names as Microsoft Project shows them: "Alex Morgan, Sam Rivera[50%]".
    pub fn resource_names(&self, t: &Task) -> String {
        t.assignments
            .iter()
            .filter_map(|a| {
                let r = self.res_by_uid(a.res)?;
                let show_units = match r.kind {
                    ResKind::Work => (a.units - 1.0).abs() > 1e-9,
                    ResKind::Material => true,
                    ResKind::Cost => false,
                };
                Some(if !show_units {
                    r.name.clone()
                } else if r.kind == ResKind::Material {
                    format!("{}[{}]", r.name, fmt_num(a.units))
                } else {
                    format!("{}[{}]", r.name, fmt_units(a.units))
                })
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Set resources from text like "Alex, Sam[50%]"; unknown names become new resources.
    pub fn set_resource_names(&mut self, ti: usize, text: &str) {
        let mut pairs: Vec<(u32, f64)> = vec![];
        for part in text.split([',', ';']) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (name, units) = match part.find('[') {
                Some(b) => {
                    let inner = part[b + 1..].trim_end_matches(']').trim();
                    let pct = inner.ends_with('%');
                    let v: Option<f64> = inner.trim_end_matches('%').trim().replace(',', ".").parse().ok();
                    (part[..b].trim(), v.map(|v| (v, pct)))
                }
                None => (part, None),
            };
            if name.is_empty() {
                continue;
            }
            let uid = if let Some(r) = self.resources.iter().find(|r| r.name.eq_ignore_ascii_case(name)) {
                r.uid
            } else {
                let uid = self.alloc_res_uid();
                self.resources.push(Resource::new(uid, name));
                self.ensure_resource_calendar(uid);
                uid
            };
            let kind = self.res_kind(uid);
            let units = match (units, kind) {
                (Some((v, _)), ResKind::Material) => v,
                (Some((v, true)), _) => v / 100.0,
                (Some((v, false)), _) => v / 100.0,
                (None, _) => self.tasks[ti].assignments.iter().find(|a| a.res == uid).map(|a| a.units).unwrap_or(1.0),
            };
            if !pairs.iter().any(|p| p.0 == uid) {
                pairs.push((uid, units));
            }
        }
        self.set_assignments(ti, &pairs);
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

    /// Remove a resource, its assignments and its own calendar.
    pub fn delete_resource(&mut self, row: usize) {
        if row >= self.resources.len() {
            return;
        }
        let r = self.resources.remove(row);
        for t in self.tasks.iter_mut() {
            t.assignments.retain(|a| a.res != r.uid);
        }
        if let Some(c) = r.calendar {
            let used = self.resources.iter().any(|x| x.calendar == Some(c))
                || self.tasks.iter().any(|t| t.calendar == Some(c))
                || self.calendars.iter().any(|x| x.base == Some(c))
                || self.calendar_uid == c;
            let is_base = self.calendar_by_uid(c).is_some_and(|x| x.is_base());
            if !used && !is_base {
                self.calendars.retain(|x| x.uid != c);
            }
        }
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
        for (lvl, name, days, _, res, _) in &rows {
            let uid = p.alloc_uid();
            let dur = (*days * DAY_MIN as f64) as i64;
            let mut t = Task::new(uid, name, dur);
            t.level = *lvl;
            t.assignments = res.iter().map(|r| Assignment::new(*r, 1.0, dur)).collect();
            p.tasks.push(t);
        }
        for (i, (_, _, _, preds, _, _)) in rows.iter().enumerate() {
            for (id, kind, lag) in preds {
                let pu = p.tasks[id - 1].uid;
                p.tasks[i].preds.push(Link { pred: pu, kind: *kind, lag: (*lag * DAY_MIN as f64) as i64 });
            }
        }
        p.tasks[5].notes = "Confirm seating with each team lead before ordering furniture.".into();
        p.tasks[19].deadline = Some((start + Duration::days(45)).and_hms_opt(17, 0, 0).unwrap());
        p.schedule();
        for (i, (_, _, _, _, _, pct)) in rows.iter().enumerate() {
            if *pct > 0 {
                p.set_percent(i, *pct);
            }
        }
        p.schedule();
        p.set_baseline();
        // Simulate a slip after the baseline was saved.
        p.set_duration(7, 6 * DAY_MIN);
        p.schedule();
        p
    }
}

/// Tasks copied (or cut) from a plan, ready to paste into this plan or another one.
///
/// The tasks keep their outline relative to each other: every copied top-level task is level 1
/// and its subtasks are below it. Pasting shifts them to the row it is pasted after.
#[derive(Clone, Debug)]
pub struct TaskClip {
    /// The copied tasks, in document order.
    pub tasks: Vec<Task>,
    /// The people used by the copies, so their assignments survive a paste into another plan.
    pub resources: Vec<Resource>,
    /// Tasks outside the copy that the copies link to, by uid and name. A paste keeps such a
    /// link only when the plan still has a task with that uid and name, so copying a task that
    /// depends on another task keeps the link, while pasting into another plan doesn't link to
    /// an unrelated task that happens to have the same uid.
    pub linked: HashMap<u32, String>,
    /// Custom fields of the plan the tasks came from, matched by field (or name) on paste.
    pub custom_fields: Vec<CustomField>,
    /// Names of the task calendars the copies use, by uid, so a calendar is kept on paste only
    /// when this plan has one with the same name.
    pub calendars: HashMap<u32, String>,
}

impl TaskClip {
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// Rows of the copied tasks that aren't inside another copied task.
    pub fn roots(&self) -> Vec<usize> {
        let mut out = vec![];
        let mut i = 0;
        while i < self.tasks.len() {
            out.push(i);
            i = clip_subtree_end(&self.tasks, i);
        }
        out
    }
}

fn clip_subtree_end(tasks: &[Task], i: usize) -> usize {
    let level = tasks[i].level;
    let mut j = i + 1;
    while j < tasks.len() && tasks[j].level > level {
        j += 1;
    }
    j
}

impl Project {
    /// Copy the selected rows, and everything under them, for pasting later. Selecting both a
    /// summary task and one of its subtasks copies it once.
    pub fn copy_rows(&self, rows: &[usize]) -> TaskClip {
        let mut roots: Vec<usize> = rows.iter().copied().filter(|&r| r < self.tasks.len()).collect();
        roots.sort_unstable();
        roots.dedup();
        // A selected subtask whose parent is also selected is already part of the copy.
        let mut picked: Vec<usize> = vec![];
        let mut covered = 0;
        for r in roots {
            if r < covered {
                continue;
            }
            covered = self.subtree_end(r);
            picked.push(r);
        }
        let mut tasks: Vec<Task> = vec![];
        let mut used: HashSet<u32> = HashSet::new();
        for &r in &picked {
            let end = self.subtree_end(r);
            let base = self.tasks[r].level;
            for t in &self.tasks[r..end] {
                let mut t = t.clone();
                // Every selected task starts a level-1 block, whatever level it had.
                t.level = t.level - base + 1;
                for a in &t.assignments {
                    used.insert(a.res);
                }
                tasks.push(t);
            }
        }
        let resources = self.resources.iter().filter(|r| used.contains(&r.uid)).cloned().collect();
        let copied: HashSet<u32> = tasks.iter().map(|t| t.uid).collect();
        let mut linked: HashMap<u32, String> = HashMap::new();
        for t in &tasks {
            for l in &t.preds {
                if !copied.contains(&l.pred) {
                    if let Some(p) = self.index_of_uid(l.pred) {
                        linked.entry(l.pred).or_insert_with(|| self.tasks[p].name.clone());
                    }
                }
            }
        }
        let mut calendars: HashMap<u32, String> = HashMap::new();
        for t in &tasks {
            if let Some(c) = t.calendar {
                if let Some(cal) = self.calendar_by_uid(c) {
                    calendars.insert(c, cal.name.clone());
                }
            }
        }
        TaskClip { tasks, resources, linked, custom_fields: self.custom_fields.clone(), calendars }
    }

    /// Paste a copy of the clipboard after row `at` (or at the end), putting its top-level tasks
    /// at `level`. Every pasted task gets a new uid; links between the copies point at the copies,
    /// and links to tasks still in this plan stay. Returns the rows of the pasted top-level tasks.
    pub fn paste_rows(&mut self, clip: &TaskClip, at: usize, level: u32) -> Vec<usize> {
        if clip.is_empty() {
            return vec![];
        }
        let at = at.min(self.tasks.len());
        let shift = level.max(1) as i64 - 1;

        // new uids in a row after the highest one in use, found once
        let first = self.alloc_uid();
        let mut new_uids: HashMap<u32, u32> = HashMap::with_capacity(clip.tasks.len());
        for (k, t) in clip.tasks.iter().enumerate() {
            new_uids.insert(t.uid, first + k as u32);
        }
        self.next_uid = first + clip.tasks.len() as u32;

        // People are matched by name; someone missing from this plan is added so work and costs
        // aren't lost. Their own calendar from the other plan isn't carried over.
        let mut res_uids: HashMap<u32, u32> = HashMap::new();
        for r in &clip.resources {
            let found = self.resources.iter().find(|x| x.name.eq_ignore_ascii_case(&r.name)).map(|x| x.uid);
            let uid = match found {
                Some(uid) => uid,
                None => {
                    let uid = self.alloc_res_uid();
                    let mut new = r.clone();
                    new.uid = uid;
                    new.calendar = None;
                    new.overallocated = false;
                    self.resources.push(new);
                    uid
                }
            };
            res_uids.insert(r.uid, uid);
        }

        let field_map: Vec<Option<usize>> = clip
            .custom_fields
            .iter()
            .map(|f| {
                self.custom_fields
                    .iter()
                    .position(|d| d.name.eq_ignore_ascii_case(&f.name))
                    .or_else(|| self.custom_fields.iter().position(|d| d.field.eq_ignore_ascii_case(&f.field)))
            })
            .collect();

        let mut pasted: Vec<Task> = Vec::with_capacity(clip.tasks.len());
        for t in &clip.tasks {
            let mut t = t.clone();
            t.uid = new_uids[&t.uid];
            t.level = (t.level as i64 + shift).max(1) as u32;
            let assignments: Vec<Assignment> = t
                .assignments
                .iter()
                .filter_map(|a| {
                    let res = *res_uids.get(&a.res)?;
                    Some(Assignment { res, units: a.units, work: a.work })
                })
                .collect();
            t.assignments = assignments;
            let mut custom = vec![String::new(); self.custom_fields.len()];
            for (k, v) in t.custom.iter().enumerate() {
                if v.is_empty() {
                    continue;
                }
                if let Some(Some(d)) = field_map.get(k) {
                    custom[*d] = v.clone();
                }
            }
            t.custom = custom;
            // A task calendar is kept only when this plan has one with the same name.
            t.calendar = t.calendar.and_then(|c| {
                let name = clip.calendars.get(&c)?;
                self.calendars.iter().find(|x| x.name.eq_ignore_ascii_case(name)).map(|x| x.uid)
            });
            pasted.push(t);
        }

        // links to tasks outside the copy, by pasted row and place among its links; they are
        // checked for loops once the copies are in place
        let rows = self.rows_by_uid();
        let mut outside: Vec<(usize, usize, Link)> = vec![];
        for (k, t) in pasted.iter_mut().enumerate() {
            let mut preds = Vec::with_capacity(t.preds.len());
            for l in &t.preds {
                let mut l = l.clone();
                if let Some(&p) = new_uids.get(&l.pred) {
                    if p == t.uid {
                        continue;
                    }
                    l.pred = p;
                } else {
                    // Keep a link to a task that is still here, but only if it is the same task
                    // the copy came from (same uid and name), never a coincidence in another plan.
                    let same = clip.linked.get(&l.pred).is_some_and(|name| {
                        rows.get(&l.pred).is_some_and(|&j| &self.tasks[j].name == name)
                    });
                    if same {
                        outside.push((at + k, preds.len(), l));
                    }
                    continue;
                }
                preds.push(l);
            }
            t.preds = preds;
        }

        self.tasks.splice(at..at, pasted);
        self.normalize_levels();
        // A copy pasted inside the task it was linked to, or after its own successors, would be
        // linked to its own summary task or make a loop: such a link isn't kept.
        let mut added = (usize::MAX, 0);
        for (row, pos, l) in outside {
            if added.0 != row {
                added = (row, 0);
            }
            let uid = self.tasks[row].uid;
            if !self.creates_cycle(l.pred, uid) {
                self.tasks[row].preds.insert(pos + added.1, l);
                added.1 += 1;
            }
        }
        clip.roots().into_iter().map(|k| at + k).collect()
    }
}

/// The strongly connected component of each node (Tarjan's algorithm, without recursion so a
/// long chain of links can't overflow the stack). `out[v]` lists the indexes into `links` of
/// the links leaving v; a link is (from, to).
fn strong_components(n: usize, out: &[Vec<usize>], links: &[(usize, usize)]) -> Vec<usize> {
    const NONE: usize = usize::MAX;
    let mut index = vec![NONE; n];
    let mut low = vec![0; n];
    let mut on_stack = vec![false; n];
    let mut comp = vec![NONE; n];
    let mut stack = vec![];
    let mut next_index = 0;
    let mut next_comp = 0;
    // (node, position in its list of links) for the nodes being explored
    let mut call: Vec<(usize, usize)> = vec![];
    for root in 0..n {
        if index[root] != NONE {
            continue;
        }
        call.push((root, 0));
        index[root] = next_index;
        low[root] = next_index;
        next_index += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&(v, pos)) = call.last() {
            if let Some(&e) = out[v].get(pos) {
                if let Some(top) = call.last_mut() {
                    top.1 += 1;
                }
                let w = links[e].1;
                if index[w] == NONE {
                    index[w] = next_index;
                    low[w] = next_index;
                    next_index += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    call.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            call.pop();
            if let Some(&(u, _)) = call.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    comp[w] = next_comp;
                    if w == v {
                        break;
                    }
                }
                next_comp += 1;
            }
        }
    }
    comp
}

pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_sunday() as i64)
}

// ---------------------------------------------------------------------------
// The scheduling pass
// ---------------------------------------------------------------------------

/// Working state of one scheduling run. Dates are computed in dependency order: a forward pass
/// for early dates (links, constraints, actuals), a backward pass for late dates and slack, and
/// for "as late as possible" tasks a second round that places them on their late dates.
struct Plan<'a> {
    p: &'a Project,
    /// Resolved calendars; tasks refer to them by index.
    pool: Vec<Cal>,
    /// Calendars each task works in (several when its resources have different calendars).
    sets: Vec<Vec<usize>>,
    /// Calendar for the task's lags and slack: its task calendar or the project calendar.
    own: Vec<usize>,
    /// Links of each leaf, including those inherited from its summary tasks.
    eff: Vec<Vec<(usize, LinkType, i64)>>,
    /// Earliest start set by the constraints of a leaf's summary tasks.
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
    fn new(p: &'a Project) -> Plan<'a> {
        let n = p.tasks.len();
        let parents = p.parents();
        // with the same UID twice, the first task, as `index_of_uid` finds it
        let uid_idx = p.rows_by_uid();
        let cal_exists = |u: u32| p.calendars.iter().any(|c| c.uid == u);

        // calendars
        let mut pool: Vec<Cal> = vec![p.calendar()];
        let mut key_idx: HashMap<(Option<u32>, Option<u32>), usize> = HashMap::new();
        key_idx.insert((None, None), 0);
        let mut get = |task_cal: Option<u32>, res_cal: Option<u32>, pool: &mut Vec<Cal>| -> usize {
            if let Some(&k) = key_idx.get(&(task_cal, res_cal)) {
                return k;
            }
            let c = match (task_cal, res_cal) {
                (Some(t), Some(r)) => Cal::resolve(&p.calendars, t).intersect(&Cal::resolve(&p.calendars, r)),
                (Some(t), None) => Cal::resolve(&p.calendars, t),
                (None, Some(r)) => Cal::resolve(&p.calendars, r),
                (None, None) => p.calendar(),
            };
            let k = match pool.iter().position(|x| *x == c) {
                Some(k) => k,
                None => {
                    pool.push(c);
                    pool.len() - 1
                }
            };
            key_idx.insert((task_cal, res_cal), k);
            k
        };
        let mut sets = vec![vec![]; n];
        let mut own = vec![0; n];
        for (i, t) in p.tasks.iter().enumerate() {
            let tc = t.calendar.filter(|u| cal_exists(*u));
            own[i] = get(tc, None, &mut pool);
            let res_cals: Vec<Option<u32>> = t
                .assignments
                .iter()
                .filter_map(|a| p.res_by_uid(a.res))
                .filter(|r| r.kind == ResKind::Work)
                .map(|r| r.calendar.filter(|u| cal_exists(*u)))
                .collect();
            let mut set = vec![];
            if res_cals.is_empty() || (tc.is_some() && t.ignore_resource_calendar) {
                set.push(own[i]);
            } else {
                for rc in res_cals {
                    let k = get(tc, rc.or(Some(p.calendar_uid)), &mut pool);
                    if !set.contains(&k) {
                        set.push(k);
                    }
                }
            }
            sets[i] = set;
        }

        // links, inherited links and constraints, children
        let summary: Vec<bool> = p.tasks.iter().map(|t| t.summary).collect();
        let mut eff: Vec<Vec<(usize, LinkType, i64)>> = vec![vec![]; n];
        let mut floor = vec![None; n];
        let mut children = vec![vec![]; n];
        for i in 0..n {
            if let Some(par) = parents[i] {
                children[par].push(i);
            }
            if summary[i] {
                continue;
            }
            let mut j = Some(i);
            while let Some(k) = j {
                for l in &p.tasks[k].preds {
                    // Project allows no finish-to-finish or start-to-finish link to a summary
                    // task (its finish comes from its subtasks); one read from a file is ignored
                    if k != i && matches!(l.kind, LinkType::FF | LinkType::SF) {
                        continue;
                    }
                    if let Some(&pi) = uid_idx.get(&l.pred) {
                        eff[i].push((pi, l.kind, l.lag));
                    }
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

        // dependency order (Kahn); tasks left over are part of a loop
        let mut indeg = vec![0usize; n];
        let mut out_edges: Vec<Vec<usize>> = vec![vec![]; n];
        for i in 0..n {
            for &(pi, _, _) in &eff[i] {
                out_edges[pi].push(i);
                indeg[i] += 1;
            }
            for &c in &children[i] {
                out_edges[c].push(i);
                indeg[i] += 1;
            }
        }
        let mut q: VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(i) = q.pop_front() {
            order.push(i);
            for &j in &out_edges[i] {
                indeg[j] -= 1;
                if indeg[j] == 0 {
                    q.push_back(j);
                }
            }
        }
        let cycle = order.len() < n;
        if cycle {
            let placed: HashSet<usize> = order.iter().copied().collect();
            order.extend((0..n).filter(|i| !placed.contains(i)));
        }

        let proj_start = pool[0].next_start(p.start.and_hms_opt(0, 0, 0).unwrap());
        Plan {
            p,
            pool,
            sets,
            own,
            eff,
            floor,
            parents,
            children,
            order,
            cycle,
            proj_start,
            alap: vec![None; n],
            start: vec![proj_start; n],
            finish: vec![proj_start; n],
            ls: vec![proj_start; n],
            lf: vec![proj_start; n],
            slack: vec![0; n],
        }
    }

    // ---- date arithmetic over a task's calendars ----

    /// Where a task wanting to start at `cand` really starts.
    fn align_start(&self, i: usize, cand: NaiveDateTime, dur: i64) -> NaiveDateTime {
        let set = &self.sets[i];
        if dur == 0 && self.pool[self.own[i]].is_period_end(cand) {
            return cand; // a milestone sits at the end of the working time it follows
        }
        set.iter().map(|&k| self.pool[k].next_start(cand)).min().unwrap_or(cand)
    }
    fn finish_of(&self, i: usize, start: NaiveDateTime, dur: i64) -> NaiveDateTime {
        if dur <= 0 {
            return start;
        }
        self.sets[i].iter().map(|&k| self.pool[k].add(self.pool[k].next_start(start), dur)).max().unwrap_or(start)
    }
    fn start_of(&self, i: usize, finish: NaiveDateTime, dur: i64) -> NaiveDateTime {
        if dur <= 0 {
            return finish;
        }
        self.sets[i].iter().map(|&k| self.pool[k].sub(self.pool[k].prev_end(finish), dur)).min().unwrap_or(finish)
    }
    fn align_finish(&self, i: usize, cand: NaiveDateTime, dur: i64) -> NaiveDateTime {
        if dur == 0 {
            return cand;
        }
        self.sets[i].iter().map(|&k| self.pool[k].prev_end(cand)).max().unwrap_or(cand)
    }

    fn forward_leaf(&mut self, i: usize) {
        let t = &self.p.tasks[i];
        let dur = t.duration.max(0);
        if let Some(a) = t.actual_start {
            self.start[i] = a;
            self.finish[i] = t.actual_finish.unwrap_or_else(|| self.finish_of(i, a, dur)).max(a);
            return;
        }
        if t.mode == TaskMode::Manual {
            let s = t.manual_start.unwrap_or(self.proj_start);
            self.start[i] = s;
            self.finish[i] = self.finish_of(i, s, dur);
            return;
        }
        let lag_cal = &self.pool[self.own[i]];
        let mut cand = self.proj_start;
        if let Some(f) = self.floor[i] {
            cand = cand.max(f);
        }
        for &(p, kind, lag) in &self.eff[i] {
            let c = match kind {
                LinkType::FS => lag_cal.add(self.finish[p], lag),
                LinkType::SS => lag_cal.add(self.start[p], lag),
                LinkType::FF => self.start_of(i, lag_cal.add(self.finish[p], lag), dur),
                LinkType::SF => self.start_of(i, lag_cal.add(self.start[p], lag), dur),
            };
            cand = cand.max(c);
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
        if let Some(a) = self.alap[i] {
            cand = cand.max(a);
        }
        let s = self.align_start(i, cand, dur);
        self.start[i] = s;
        self.finish[i] = self.finish_of(i, s, dur);
    }

    fn forward(&mut self) {
        let rounds = if self.cycle { 4 } else { 1 };
        for _ in 0..rounds {
            for k in 0..self.order.len() {
                let i = self.order[k];
                if self.p.tasks[i].summary {
                    let ch = &self.children[i];
                    if let (Some(s), Some(f)) = (ch.iter().map(|&c| self.start[c]).min(), ch.iter().map(|&c| self.finish[c]).max()) {
                        self.start[i] = s;
                        self.finish[i] = f;
                    }
                } else {
                    self.forward_leaf(i);
                }
            }
        }
    }

    fn backward(&mut self) {
        let n = self.p.tasks.len();
        let pf = (0..n).map(|i| self.finish[i]).max().unwrap_or(self.proj_start);
        // successors of each task (a link from a summary task stays on the summary task)
        let mut succ: Vec<Vec<(usize, LinkType, i64)>> = vec![vec![]; n];
        for s in 0..n {
            for &(p, kind, lag) in &self.eff[s] {
                succ[p].push((s, kind, lag));
            }
        }
        // What links from a summary task (or one above it) allow: the latest finish, which holds
        // for all its subtasks, and the latest start, which holds for the subtasks it starts with.
        let mut sum_lf: Vec<Option<NaiveDateTime>> = vec![None; n];
        let mut sum_ls: Vec<Option<NaiveDateTime>> = vec![None; n];
        let min = |a: Option<NaiveDateTime>, b: NaiveDateTime| Some(a.map_or(b, |a| a.min(b)));
        for k in (0..self.order.len()).rev() {
            let i = self.order[k];
            let t = &self.p.tasks[i];
            let parent = self.parents[i];
            if t.summary {
                let mut f = parent.and_then(|q| sum_lf[q]);
                let mut st = parent.filter(|&q| self.start[q] == self.start[i]).and_then(|q| sum_ls[q]);
                for &(s, kind, lag) in &succ[i] {
                    let lc = &self.pool[self.own[s]];
                    match kind {
                        LinkType::FS => f = min(f, lc.add(self.ls[s], -lag)),
                        LinkType::FF => f = min(f, lc.add(self.lf[s], -lag)),
                        LinkType::SS => st = min(st, lc.add(self.ls[s], -lag)),
                        LinkType::SF => st = min(st, lc.add(self.lf[s], -lag)),
                    }
                }
                sum_lf[i] = f;
                sum_ls[i] = st;
                continue;
            }
            let dur = t.duration.max(0);
            let mut lf = pf;
            for &(s, kind, lag) in &succ[i] {
                let lc = &self.pool[self.own[s]];
                let c = match kind {
                    LinkType::FS => lc.add(self.ls[s], -lag),
                    LinkType::SS => self.finish_of(i, lc.add(self.ls[s], -lag), dur),
                    LinkType::FF => lc.add(self.lf[s], -lag),
                    LinkType::SF => self.finish_of(i, lc.add(self.lf[s], -lag), dur),
                };
                lf = lf.min(c);
            }
            if let Some(q) = parent {
                if let Some(f) = sum_lf[q] {
                    lf = lf.min(f);
                }
                if let (Some(st), true) = (sum_ls[q], self.start[q] == self.start[i]) {
                    lf = lf.min(self.finish_of(i, st, dur));
                }
            }
            match (t.constraint_kind(), t.constraint) {
                (ConstraintType::Mso | ConstraintType::Mfo, Some(_)) => lf = lf.min(self.finish[i]),
                (ConstraintType::Snlt, Some(c)) => lf = lf.min(self.finish_of(i, c, dur)),
                (ConstraintType::Fnlt, Some(c)) => lf = lf.min(c),
                _ => {}
            }
            if let Some(d) = t.deadline {
                lf = lf.min(d);
            }
            if t.actual_finish.is_some() {
                lf = self.finish[i];
            }
            let lf = self.align_finish(i, lf, dur);
            self.lf[i] = lf;
            self.ls[i] = self.start_of(i, lf, dur);
            self.slack[i] = self.pool[self.sets[i][0]].work_between(self.finish[i], lf);
        }
        for k in 0..self.order.len() {
            let i = self.order[k];
            if self.p.tasks[i].summary {
                let ch = &self.children[i];
                if let (Some(s), Some(f)) = (ch.iter().map(|&c| self.ls[c]).min(), ch.iter().map(|&c| self.lf[c]).max()) {
                    self.ls[i] = s;
                    self.lf[i] = f;
                }
            }
        }
    }

    fn run(&mut self) {
        self.forward();
        self.backward();
        let alap: Vec<usize> = (0..self.p.tasks.len())
            .filter(|&i| {
                let t = &self.p.tasks[i];
                !t.summary && t.mode == TaskMode::Auto && t.actual_start.is_none() && t.constraint_kind() == ConstraintType::Alap
            })
            .collect();
        if !alap.is_empty() {
            for &i in &alap {
                self.alap[i] = Some(self.ls[i]);
            }
            self.forward();
            self.backward();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn dt(y: i32, m: u32, day: u32, h: u32) -> NaiveDateTime {
        d(y, m, day).and_hms_opt(h, 0, 0).unwrap()
    }

    /// Mon 2026-12-07 start; A (2d) -> B (3d).
    fn chain() -> Project {
        let mut p = Project::new_blank(d(2026, 12, 7));
        for (k, name, days) in [(0, "A", 2), (1, "B", 3)] {
            let uid = p.alloc_uid();
            let mut t = Task::new(uid, name, days * DAY_MIN);
            if k == 1 {
                t.preds.push(Link { pred: 1, kind: LinkType::FS, lag: 0 });
            }
            p.tasks.push(t);
        }
        p.schedule();
        p
    }

    #[test]
    fn a_plan_with_numbers_out_of_range_opens_and_works() {
        let mut p = chain();
        p.minutes_per_day = i64::MAX / 3;
        p.minutes_per_week = -5;
        p.days_per_month = 1000;
        p.tasks[0].uid = u32::MAX;
        p.tasks[1].preds[0] = Link { pred: u32::MAX, kind: LinkType::FS, lag: i64::MIN };
        p.tasks[1].duration = i64::MAX;
        p.next_uid = u32::MAX;
        let uid = p.alloc_res_uid();
        p.resources.push(Resource::new(uid, "Sam"));
        p.resources[0].uid = u32::MAX - 1;
        p.resources[0].rate = 1e300;
        p.tasks[0].assignments.push(Assignment::new(u32::MAX - 1, 1.0, i64::MIN));
        p.next_res_uid = u32::MAX;
        let mut p: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        p.after_load();
        assert_eq!((p.minutes_per_day, p.minutes_per_week, p.days_per_month), (DAY_MIN, DAY_MIN * 5, 20));
        // the link and the assignment still go to the same task and person
        let a = p.tasks[0].uid;
        assert!(a <= UID_LIMIT && p.tasks[1].preds[0].pred == a);
        assert!(p.resources[0].uid <= UID_LIMIT && p.tasks[0].assignments[0].res == p.resources[0].uid);
        // (a debug build panics on overflow; these did before)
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
        // a lead of one day, then SS + 1 day
        p.tasks[1].preds[0].lag = -DAY_MIN;
        p.schedule();
        assert_eq!(p.tasks[1].start, dt(2026, 12, 8, 8));
        p.tasks[1].preds[0] = Link { pred: 1, kind: LinkType::SS, lag: DAY_MIN };
        p.schedule();
        assert_eq!(p.tasks[1].start, dt(2026, 12, 8, 8));
        // A's start drives B's start, so A has no slack
        assert_eq!(p.tasks[0].slack, 0);
    }

    #[test]
    fn calendars_shape_the_dates() {
        let mut p = chain();
        // the project calendar gets a holiday on Wednesday
        p.calendars[0].exceptions.push(CalException { name: "Off".into(), from: d(2026, 12, 9), to: d(2026, 12, 9), periods: vec![] });
        p.schedule();
        assert_eq!((p.tasks[1].start, p.tasks[1].finish), (dt(2026, 12, 10, 8), dt(2026, 12, 14, 17)));
        // a person who only works mornings stretches the task they're assigned to
        let r = p.alloc_res_uid();
        p.resources.push(Resource::new(r, "Ana"));
        let c = p.ensure_resource_calendar(r).unwrap();
        let cal = p.calendars.iter_mut().find(|x| x.uid == c).unwrap();
        for wd in 1..=5 {
            cal.week[wd] = Some(vec![(480, 720)]);
        }
        p.set_assignments(0, &[(r, 1.0)]);
        p.schedule();
        // mornings Mon, Tue, (Wednesday is the holiday), Thu, Fri
        assert_eq!(p.tasks[0].finish, dt(2026, 12, 11, 12));
        // a task calendar with 24-hour days, ignoring the person's calendar
        let uid = p.alloc_cal_uid();
        let mut h24 = WorkCalendar::standard(uid);
        h24.name = "24 Hours".into();
        h24.week = std::array::from_fn(|_| Some(vec![(0, 1440)]));
        p.calendars.push(h24);
        p.tasks[0].calendar = Some(uid);
        p.tasks[0].ignore_resource_calendar = true;
        p.schedule();
        // from the project start (8:00) round the clock
        assert_eq!(p.tasks[0].finish, dt(2026, 12, 8, 0));
    }

    #[test]
    fn typed_dates_and_lengths() {
        // a non-ASCII letter where the date would be cut, and a date followed by words
        assert_eq!(parse_date("my résumé"), None);
        assert_eq!(parse_date("mar. 15 dé"), None);
        assert_eq!(parse_date("2026-11-30 outage report"), None);
        assert_eq!(parse_date("2026-11-30T08:00:00"), Some(d(2026, 11, 30)));
        let p = chain();
        assert_eq!(p.parse_dur("30dk"), Some(30));
        assert_eq!(p.parse_dur("2 hafta"), Some(2 * p.minutes_per_week));
        // a day length of 0 minutes doesn't divide by zero
        assert!(!fmt_lag_in(90, 0, 2400).is_empty());
    }

    #[test]
    fn a_loop_through_a_summary_is_refused() {
        // 1 Phase { 2 A, 3 B }, 4 Review after Phase: A after Review would be a loop
        let mut p = Project::new_blank(d(2026, 12, 7));
        for (name, level) in [("Phase", 1), ("A", 2), ("B", 2), ("Review", 1)] {
            let uid = p.alloc_uid();
            let mut t = Task::new(uid, name, DAY_MIN);
            t.level = level;
            p.tasks.push(t);
        }
        p.tasks[3].preds.push(Link { pred: 1, kind: LinkType::FS, lag: 0 });
        p.normalize_levels();
        p.schedule();
        assert!(p.creates_cycle(4, 2));
        assert!(!p.creates_cycle(2, 3), "B after A inside the phase is fine");
    }

    #[test]
    fn dropping_loops_keeps_the_links_checking_each_one_would() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut dropped = 0;
        for round in 0..400 {
            let n = 2 + rnd(14) as usize;
            let mut p = Project::new_blank(d(2026, 12, 7));
            for i in 0..n {
                // now and then two tasks share a UID, as in a damaged file
                let uid = if i > 0 && rnd(20) == 0 { p.tasks[rnd(i as u64) as usize].uid } else { p.alloc_uid() };
                let mut t = Task::new(uid, "t", DAY_MIN);
                t.level = 1 + rnd(3) as u32;
                p.tasks.push(t);
            }
            p.normalize_levels();
            let uids: Vec<u32> = p.tasks.iter().map(|t| t.uid).collect();
            for _ in 0..rnd(3 * n as u64) {
                let s = rnd(n as u64) as usize;
                // mostly other tasks, sometimes itself, sometimes a task that isn't there
                let pred = if rnd(25) == 0 { 999 } else { uids[rnd(n as u64) as usize] };
                p.tasks[s].preds.push(Link { pred, kind: LinkType::FS, lag: 0 });
            }
            let mut want = p.clone();
            for k in 0..want.tasks.len() {
                let links = std::mem::take(&mut want.tasks[k].preds);
                for l in links {
                    let su = want.tasks[k].uid;
                    if !want.creates_direct_cycle(l.pred, su) {
                        want.tasks[k].preds.push(l);
                    }
                }
            }
            let before: usize = p.tasks.iter().map(|t| t.preds.len()).sum();
            p.drop_direct_cycles();
            for (a, b) in p.tasks.iter().zip(&want.tasks) {
                assert_eq!(a.preds, b.preds, "round {round}");
            }
            dropped += before - p.tasks.iter().map(|t| t.preds.len()).sum::<usize>();
        }
        assert!(dropped > 500, "the plans had loops to drop ({dropped})");
    }

    #[test]
    fn predecessor_text_for_a_list_matches_one_at_a_time() {
        let mut p = chain();
        // a second task with A's UID: links name the first one, as `index_of_uid` does
        let mut dup = Task::new(1, "A again", DAY_MIN);
        dup.preds.push(Link { pred: 2, kind: LinkType::SS, lag: DAY_MIN });
        p.tasks.push(dup);
        p.tasks[1].preds.push(Link { pred: 42, kind: LinkType::FS, lag: 0 });
        let rows = p.rows_by_uid();
        assert_eq!(rows[&1], 0);
        for t in &p.tasks {
            assert_eq!(p.pred_text_in(t, &rows), p.pred_text(t));
        }
        assert_eq!(p.pred_text(&p.tasks[1]), "1");
    }

    #[test]
    fn far_off_dates_from_a_damaged_file_are_dropped() {
        let mut p = chain();
        p.calendars[0].exceptions.push(CalException { name: "x".into(), from: NaiveDate::MAX, to: NaiveDate::MAX, periods: vec![] });
        p.tasks[0].deadline = NaiveDate::MAX.and_hms_opt(0, 0, 0);
        p.after_load();
        assert!(p.calendars[0].exceptions.is_empty());
        assert_eq!(p.tasks[0].deadline, None);
    }

    #[test]
    fn custom_input_follows_the_column_kind() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.custom_fields = ["Number1", "Cost1", "Start1", "Finish1", "Duration1", "Flag1"]
            .into_iter()
            .map(|n| CustomField { name: n.into(), field: n.into(), field_id: 0x0B40_0000 + task_field_id(n).unwrap() as u32, numeric: false })
            .collect();
        let ok = |k: usize, v: &str| p.custom_input(k, v).unwrap();
        assert_eq!(ok(0, "12,5"), "12.5");
        assert_eq!(ok(1, "$1,200"), "1200");
        assert_eq!(ok(2, "2026-03-04"), "2026-03-04 08:00");
        assert_eq!(ok(3, "2026-03-04"), "2026-03-04 17:00");
        assert_eq!(ok(4, "2d"), "2 days");
        assert_eq!(ok(4, "45m"), "0.75 hrs");
        assert_eq!(ok(4, "7m"), "7 mins");
        assert_eq!(ok(5, "x"), FLAG_YES);
        assert_eq!(ok(5, "no"), "");
        for k in 0..6 {
            assert_eq!(ok(k, "  "), "");
            assert!(p.custom_input(k, "banana").is_err(), "column {k}");
        }
    }

    /// Tasks from (name, outline level, days), with uids 1, 2, 3 ... in row order.
    fn outline(rows: &[(&str, u32, i64)]) -> Project {
        let mut p = Project::new_blank(d(2026, 12, 7));
        for &(name, level, days) in rows {
            let uid = p.alloc_uid();
            let mut t = Task::new(uid, name, days * DAY_MIN);
            t.level = level;
            p.tasks.push(t);
        }
        p
    }

    #[test]
    fn dates_with_odd_text_or_short_years() {
        // a non-ASCII character where the time would be cut doesn't panic
        assert_eq!(parse_datetime("Tür öffnen"), None);
        assert_eq!(parse_datetime("TBD – next sprint"), None);
        assert_eq!(parse_datetime("2026-12-07T08:00:00"), Some((d(2026, 12, 7), chrono::NaiveTime::from_hms_opt(8, 0, 0))));
        // two-digit years are this century (or the last), four-digit ones stay as typed
        assert_eq!(parse_date("12/5/25"), Some(d(2025, 12, 5)));
        assert_eq!(parse_date("5 Dec 25"), Some(d(2025, 12, 5)));
        assert_eq!(parse_date("Dec 5 25"), Some(d(2025, 12, 5)));
        assert_eq!(parse_date("31.12.99"), Some(d(1999, 12, 31)));
        assert_eq!(parse_date("5 Dec 2025"), Some(d(2025, 12, 5)));
        assert_eq!(parse_date("12/05/2025"), Some(d(2025, 12, 5)));
        assert_eq!(parse_date("Fri 05 Dec 1975"), Some(d(1975, 12, 5)));
    }

    #[test]
    fn huge_lengths_do_not_overflow() {
        assert!(!fmt_custom_duration(i64::MAX, DAY_MIN).is_empty());
        assert_eq!(duration_unit(i64::MAX, DAY_MIN), 3);
        assert!(!fmt_lag_in(i64::MIN, DAY_MIN, 5 * DAY_MIN).is_empty());
        let p = chain();
        let big = p.parse_dur("99999999999999999999d").unwrap();
        assert!(!fmt_custom_duration(big, DAY_MIN).is_empty());
    }

    #[test]
    fn a_start_link_from_a_summary_holds_only_the_subtasks_it_starts_with() {
        // Phase { A 2d, B 2d after A }, C 10d starting with Phase
        let mut p = outline(&[("Phase", 1, 0), ("A", 2, 2), ("B", 2, 2), ("C", 1, 10)]);
        p.tasks[2].preds.push(Link { pred: 2, kind: LinkType::FS, lag: 0 });
        p.tasks[3].preds.push(Link { pred: 1, kind: LinkType::SS, lag: 0 });
        p.schedule();
        assert!(p.tasks[1].critical, "A starts the phase that C starts with");
        assert_eq!(p.tasks[2].slack, 6 * DAY_MIN);
        assert!(!p.tasks[2].critical);
        // a link from the phase's finish still holds every subtask
        p.tasks[3].preds[0].kind = LinkType::FS;
        p.schedule();
        assert!(p.tasks[1].critical && p.tasks[2].critical);
        assert_eq!(p.tasks[2].slack, 0);
    }

    #[test]
    fn a_summary_task_has_no_finish_links_into_it() {
        // Phase { A 1d, B 1d }, X 5d
        let mut p = outline(&[("Phase", 1, 0), ("A", 2, 1), ("B", 2, 1), ("X", 1, 5)]);
        p.schedule();
        assert!(p.parse_preds(0, "4FF").is_err());
        assert!(p.parse_preds(0, "4SF").is_err());
        assert!(p.parse_preds(0, "4SS").is_ok());
        assert!(p.parse_preds(1, "4FF").is_ok());
        // one read from a file is ignored, as Microsoft Project does
        p.tasks[0].preds.push(Link { pred: 4, kind: LinkType::FF, lag: 0 });
        p.schedule();
        assert_eq!(p.tasks[1].start, dt(2026, 12, 7, 8));
        assert_eq!(p.tasks[2].start, dt(2026, 12, 7, 8));
    }

    #[test]
    fn links_from_summaries_scale_with_the_tasks() {
        // ten phases of 300 tasks, each phase after the one before
        let mut rows = vec![];
        for _ in 0..10 {
            rows.push(("Phase", 1, 0));
            for _ in 0..300 {
                rows.push(("Task", 2, 1));
            }
        }
        let mut p = outline(&rows);
        for k in 1..10 {
            let prev = p.tasks[(k - 1) * 301].uid;
            p.tasks[k * 301].preds.push(Link { pred: prev, kind: LinkType::FS, lag: 0 });
        }
        p.schedule();
        let last = &p.tasks[9 * 301 + 1];
        assert_eq!(last.start, p.tasks[8 * 301].finish + Duration::hours(15));
        assert!(p.tasks.iter().filter(|t| !t.summary).all(|t| t.critical));
    }

    #[test]
    fn a_task_gets_its_own_values_back_when_it_stops_being_a_summary() {
        let mut p = outline(&[("X", 1, 5), ("Y", 1, 2)]);
        p.tasks[0].task_type = TaskType::FixedUnits;
        p.tasks[1].percent = 40;
        p.tasks[1].actual_start = Some(dt(2026, 12, 7, 8));
        p.schedule();
        // indent Y under X
        p.tasks[1].level = 2;
        p.schedule();
        assert_eq!((p.tasks[0].task_type, p.tasks[0].duration, p.tasks[0].percent), (TaskType::FixedDuration, 2 * DAY_MIN, 40));
        // and outdent it again
        p.tasks[1].level = 1;
        p.schedule();
        assert_eq!((p.tasks[0].task_type, p.tasks[0].duration, p.tasks[0].percent), (TaskType::FixedUnits, 5 * DAY_MIN, 0));
        assert!(!p.tasks[0].summary && p.tasks[0].own.is_none());
    }

    #[test]
    fn milestones_do_not_count_toward_a_summary_percent_complete() {
        let mut p = outline(&[("Phase", 1, 0), ("A", 2, 0), ("Done", 2, 0)]);
        p.tasks[1].duration = 60;
        p.tasks[1].percent = 100;
        p.tasks[2].milestone = true;
        p.schedule();
        assert_eq!(p.tasks[0].percent, 100);
        // only milestones: their average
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
        assert_eq!(p.index_of_uid(1), Some(0));
        assert_eq!(p.tasks[2].start, dt(2026, 12, 9, 8));
    }

    #[test]
    fn a_pasted_copy_is_not_linked_to_its_own_summary() {
        // Design { A }, Review after Design
        let mut p = outline(&[("Design", 1, 0), ("A", 2, 1), ("Review", 1, 1)]);
        p.tasks[2].preds.push(Link { pred: 1, kind: LinkType::FS, lag: 0 });
        p.schedule();
        let clip = p.copy_rows(&[2]);
        // pasted inside Design, the copy would follow its own summary task
        let rows = p.paste_rows(&clip, 2, 2);
        assert_eq!(rows, vec![2]);
        assert_eq!(p.tasks[2].level, 2);
        assert!(p.tasks[2].preds.is_empty());
        // pasted after it, the link stays
        let rows = p.paste_rows(&clip, p.tasks.len(), 1);
        assert_eq!(p.tasks[rows[0]].preds, vec![Link { pred: 1, kind: LinkType::FS, lag: 0 }]);
        p.schedule();
        assert!(!p.cycle_warning);
        // every copy got its own uid
        let mut uids: Vec<u32> = p.tasks.iter().map(|t| t.uid).collect();
        uids.sort_unstable();
        uids.dedup();
        assert_eq!(uids.len(), p.tasks.len());
    }
}
