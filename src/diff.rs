//! Comparing two versions of a plan, and merging the changes made in another copy of it.
//!
//! Tasks and resources are matched by their unique ids (UID), the way Microsoft Project
//! matches them, so renamed or moved tasks are still recognised. `compare` lists what changed
//! between two versions in plain words (used by Compare, the time machine and the status
//! report); `plan_merge` and `apply_merge` do a three-way merge of someone else's copy into the
//! open plan, given the version both copies started from.

use crate::model::*;
use chrono::NaiveDateTime;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// A task field that people edit (computed dates are compared separately, as moves).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Field {
    Name,
    Duration,
    Percent,
    Mode,
    ManualStart,
    Constraint,
    Deadline,
    Milestone,
    Preds,
    People,
    Notes,
    Priority,
    ActualStart,
    ActualFinish,
    TaskType,
    Calendar,
    /// A custom field, by its underlying name ("Number1", "Text3").
    Custom(String),
    /// Where the task sits in the outline (parent and level).
    Outline,
}

impl Field {
    /// Everyday name of the field.
    pub fn label(&self) -> String {
        match self {
            Field::Name => "Name".into(),
            Field::Duration => "Duration".into(),
            Field::Percent => "% complete".into(),
            Field::Mode => "Scheduling".into(),
            Field::ManualStart => "Manual start".into(),
            Field::Constraint => "Constraint".into(),
            Field::Deadline => "Deadline".into(),
            Field::Milestone => "Milestone".into(),
            Field::Preds => "Comes after".into(),
            Field::People => "People".into(),
            Field::Notes => "Notes".into(),
            Field::Priority => "Priority".into(),
            Field::ActualStart => "Actual start".into(),
            Field::ActualFinish => "Actual finish".into(),
            Field::TaskType => "Task type".into(),
            Field::Calendar => "Task calendar".into(),
            Field::Custom(f) => f.clone(),
            Field::Outline => "Place in the outline".into(),
        }
    }

    /// The label as `p` calls it: a custom field by its column name ("Best case (days)").
    pub fn label_in(&self, p: &Project) -> String {
        match self {
            Field::Custom(f) => p.custom_fields.iter().find(|c| &c.field == f && !c.name.is_empty()).map(|c| c.name.clone()).unwrap_or_else(|| f.clone()),
            _ => self.label(),
        }
    }

    /// Fields compared for a task (summary tasks get their dates and length from their subtasks).
    fn for_task(p: &Project, t: &Task) -> Vec<Field> {
        let mut v = vec![
            Field::Name,
            Field::Notes,
            Field::Outline,
            Field::Mode,
            Field::ManualStart,
            Field::Constraint,
            Field::Deadline,
            Field::Preds,
            Field::Priority,
        ];
        if !t.summary {
            v.extend([
                Field::Duration,
                Field::Percent,
                Field::Milestone,
                Field::People,
                Field::ActualStart,
                Field::ActualFinish,
                Field::TaskType,
                Field::Calendar,
            ]);
        }
        v.extend(
            p.custom_fields
                .iter()
                .map(|c| Field::Custom(c.field.clone())),
        );
        v
    }
}

fn dt(v: Option<NaiveDateTime>) -> Value {
    v.map(|d| json!(d.format("%Y-%m-%dT%H:%M").to_string()))
        .unwrap_or(Value::Null)
}

fn parse_dt(v: &Value) -> Option<NaiveDateTime> {
    v.as_str()
        .and_then(|s| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok())
}

/// The UID of task `i`'s outline parent (0 at the top level).
fn parent_uid(p: &Project, parents: &[Option<usize>], i: usize) -> u32 {
    parents[i].map(|k| p.tasks[k].uid).unwrap_or(0)
}

/// A field's value, comparable between versions (links and people by UID).
fn value(p: &Project, parents: &[Option<usize>], i: usize, f: &Field) -> Value {
    let t = &p.tasks[i];
    match f {
        Field::Name => json!(t.name.trim()),
        Field::Duration => json!(t.duration),
        Field::Percent => json!(t.percent),
        Field::Mode => json!(t.mode == TaskMode::Manual),
        Field::ManualStart => {
            if t.mode == TaskMode::Manual {
                dt(t.manual_start)
            } else {
                Value::Null
            }
        }
        Field::Constraint => match t.constraint_kind() {
            ConstraintType::Asap => Value::Null,
            k => json!([k.to_ms(), dt(t.constraint)]),
        },
        Field::Deadline => dt(t.deadline),
        Field::Milestone => json!(t.milestone),
        Field::Preds => {
            let mut l: Vec<(u32, i64, i64)> = t
                .preds
                .iter()
                .map(|l| (l.pred, l.kind.to_ms(), l.lag))
                .collect();
            l.sort();
            json!(l)
        }
        Field::People => {
            let mut a: Vec<(u32, i64)> = t
                .assignments
                .iter()
                .map(|a| (a.res, (a.units * 1000.0).round() as i64))
                .collect();
            a.sort();
            json!(a)
        }
        Field::Notes => json!(t.notes.trim().replace("\r\n", "\n")),
        Field::Priority => json!(t.priority),
        Field::ActualStart => dt(t.actual_start),
        Field::ActualFinish => dt(t.actual_finish),
        Field::TaskType => json!([t.task_type.to_ms(), t.effort_driven]),
        Field::Calendar => json!(t.calendar),
        Field::Custom(name) => {
            let v = p
                .custom_fields
                .iter()
                .position(|c| &c.field == name)
                .map(|k| p.custom_value(i, k).trim().to_string())
                .unwrap_or_default();
            json!(v)
        }
        Field::Outline => json!([parent_uid(p, parents, i), t.level]),
    }
}

/// A field's value in words, for showing a change.
fn show(p: &Project, parents: &[Option<usize>], i: usize, f: &Field) -> String {
    let t = &p.tasks[i];
    let date = |d: Option<NaiveDateTime>| d.map(fmt_date).unwrap_or_else(|| "none".into());
    match f {
        Field::Name => t.name.clone(),
        Field::Duration => p.fmt_dur(t.duration),
        Field::Percent => format!("{}%", t.percent),
        Field::Mode => (if t.mode == TaskMode::Manual {
            "manual"
        } else {
            "automatic"
        })
        .into(),
        Field::ManualStart => date(t.manual_start),
        Field::Constraint => match t.constraint_kind() {
            ConstraintType::Asap => "none".into(),
            k => format!("{} {}", k.label(), date(t.constraint)),
        },
        Field::Deadline => date(t.deadline),
        Field::Milestone => (if t.milestone { "yes" } else { "no" }).into(),
        Field::Preds => {
            let names: Vec<String> = t
                .preds
                .iter()
                .filter_map(|l| p.index_of_uid(l.pred))
                .map(|k| format!("\"{}\"", p.tasks[k].name))
                .collect();
            if names.is_empty() {
                "nothing".into()
            } else {
                names.join(", ")
            }
        }
        Field::People => {
            let s = p.resource_names(t);
            if s.is_empty() {
                "nobody".into()
            } else {
                s
            }
        }
        Field::Notes => {
            let s = t.notes.trim();
            if s.is_empty() {
                "empty".into()
            } else {
                crate::easy::short_name(s.lines().next().unwrap_or(""))
            }
        }
        Field::Priority => t.priority.to_string(),
        Field::ActualStart => date(t.actual_start),
        Field::ActualFinish => date(t.actual_finish),
        Field::TaskType => t.task_type.label().into(),
        Field::Calendar => t
            .calendar
            .and_then(|c| p.calendar_by_uid(c))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "project calendar".into()),
        Field::Custom(name) => p
            .custom_fields
            .iter()
            .position(|c| &c.field == name)
            .map(|k| p.custom_value(i, k).to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "empty".into()),
        Field::Outline => {
            match parents[i] {
                Some(k) => format!("under \"{}\"", p.tasks[k].name),
                None => "top level".into(),
            }
        }
    }
}

/// Set a field from a value made by `value` (on another version of the same plan).
fn set(p: &mut Project, i: usize, f: &Field, v: &Value) {
    let t = &mut p.tasks[i];
    match f {
        Field::Name => t.name = v.as_str().unwrap_or_default().to_string(),
        Field::Duration => t.duration = v.as_i64().unwrap_or(t.duration),
        Field::Percent => t.percent = v.as_u64().unwrap_or(0).min(100) as u8,
        Field::Mode => {
            t.mode = if v.as_bool() == Some(true) {
                TaskMode::Manual
            } else {
                TaskMode::Auto
            }
        }
        Field::ManualStart => t.manual_start = parse_dt(v),
        Field::Constraint => match v.as_array() {
            Some(a) if a.len() == 2 => {
                t.constraint_type = ConstraintType::from_ms(a[0].as_i64().unwrap_or(0));
                t.constraint = parse_dt(&a[1]);
            }
            _ => {
                t.constraint_type = ConstraintType::Asap;
                t.constraint = None;
            }
        },
        Field::Deadline => t.deadline = parse_dt(v),
        Field::Milestone => t.milestone = v.as_bool() == Some(true),
        Field::Preds => {
            t.preds = v
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            let x = x.as_array()?;
                            Some(Link {
                                pred: x.first()?.as_u64()? as u32,
                                kind: LinkType::from_ms(x.get(1)?.as_i64()?),
                                lag: x.get(2)?.as_i64()?,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
        Field::People => {
            let pairs: Vec<(u32, f64)> = v
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            Some((
                                x.get(0)?.as_u64()? as u32,
                                x.get(1)?.as_i64()? as f64 / 1000.0,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            p.set_assignments(i, &pairs);
        }
        Field::Notes => t.notes = v.as_str().unwrap_or_default().to_string(),
        Field::Priority => t.priority = v.as_u64().unwrap_or(500) as u32,
        Field::ActualStart => t.actual_start = parse_dt(v),
        Field::ActualFinish => t.actual_finish = parse_dt(v),
        Field::TaskType => {
            if let Some(a) = v.as_array() {
                t.task_type = TaskType::from_ms(a.first().and_then(|x| x.as_i64()).unwrap_or(0));
                t.effort_driven = a.get(1).and_then(|x| x.as_bool()).unwrap_or(false);
            }
        }
        Field::Calendar => t.calendar = v.as_u64().map(|c| c as u32),
        Field::Custom(name) => {
            if let Some(k) = p.custom_fields.iter().position(|c| &c.field == name) {
                p.set_custom_value(i, k, v.as_str().unwrap_or_default().to_string());
            }
        }
        // moves are done by `move_task`
        Field::Outline => {}
    }
}

// ----------------------------------------------------------------------------------------
// Comparing
// ----------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct FieldChange {
    pub field: Field,
    /// What the field is called in the newer plan.
    pub label: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TaskChangeKind {
    Added,
    Removed,
    Changed(Vec<FieldChange>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskChange {
    pub uid: u32,
    /// The name in the newer version (or the old name of a removed task).
    pub name: String,
    pub kind: TaskChangeKind,
    /// How many working days later (+) or earlier (−) the task finishes; 0 if it didn't move.
    pub finish_shift: f64,
    pub start_shift: f64,
    pub summary: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub tasks: Vec<TaskChange>,
    /// People added and removed (names).
    pub people_added: Vec<String>,
    pub people_removed: Vec<String>,
    pub finish_before: Option<NaiveDateTime>,
    pub finish_after: Option<NaiveDateTime>,
    /// Working days the project's finish moved (+ later).
    pub finish_shift: f64,
    /// Tasks completed in the newer version that weren't in the older one.
    pub completed: Vec<u32>,
    /// Tasks started (from 0% to more).
    pub started: Vec<u32>,
}

impl Comparison {
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
            && self.people_added.is_empty()
            && self.people_removed.is_empty()
            && self.finish_shift.abs() < 0.05
    }
    pub fn count(&self, f: impl Fn(&TaskChange) -> bool) -> usize {
        self.tasks.iter().filter(|c| f(c)).count()
    }
    /// One line saying what changed, e.g. "3 tasks changed, 1 added · finish 2 days later".
    pub fn headline(&self) -> String {
        let added = self.count(|c| c.kind == TaskChangeKind::Added);
        let removed = self.count(|c| c.kind == TaskChangeKind::Removed);
        let changed = self.count(|c| matches!(c.kind, TaskChangeKind::Changed(_)));
        let mut parts = vec![];
        let n = |k: usize, w: &str| format!("{k} task{} {w}", if k == 1 { "" } else { "s" });
        if changed > 0 {
            parts.push(n(changed, "changed"));
        }
        if added > 0 {
            parts.push(n(added, "added"));
        }
        if removed > 0 {
            parts.push(n(removed, "removed"));
        }
        if !self.people_added.is_empty() {
            parts.push(format!("{} added", self.people_added.join(", ")));
        }
        let mut s = if parts.is_empty() {
            "No changes to tasks".to_string()
        } else {
            parts.join(", ")
        };
        if self.finish_shift.abs() >= 0.05 {
            s.push_str(&format!(" · finish {}", shift_words(self.finish_shift)));
        }
        s
    }
}

/// "2 days later", "half a day earlier", "on time".
pub fn shift_words(days: f64) -> String {
    let a = days.abs();
    if a < 0.05 {
        return "unchanged".into();
    }
    let amount = if (a - 0.5).abs() < 0.05 {
        "half a day".to_string()
    } else if (a - 1.0).abs() < 0.05 {
        "1 day".to_string()
    } else if a.fract().abs() < 0.05 || a.fract() > 0.95 {
        format!("{} days", a.round())
    } else {
        format!("{:.1} days", a)
    };
    format!("{amount} {}", if days > 0.0 { "later" } else { "earlier" })
}

/// Working days from `a` to `b` on the project calendar (negative when `b` is earlier).
pub fn work_days(p: &Project, a: NaiveDateTime, b: NaiveDateTime) -> f64 {
    days_on(&p.calendar(), p, a, b)
}

/// `work_days` on a calendar already built (building it for every task is slow).
fn days_on(cal: &crate::calendar::Cal, p: &Project, a: NaiveDateTime, b: NaiveDateTime) -> f64 {
    let mpd = p.minutes_per_day.max(1) as f64;
    if b >= a {
        cal.work_between(a, b) as f64 / mpd
    } else {
        -(cal.work_between(b, a) as f64 / mpd)
    }
}

/// What changed from `old` to `new`. Both should be scheduled.
pub fn compare(old: &Project, new: &Project) -> Comparison {
    let mut out = Comparison::default();
    let old_idx: HashMap<u32, usize> = old
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.uid, i))
        .collect();
    let new_idx: HashMap<u32, usize> = new
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.uid, i))
        .collect();
    let (op, np) = (old.parents(), new.parents());
    let cal = new.calendar();
    for (j, t) in new.tasks.iter().enumerate() {
        let Some(&i) = old_idx.get(&t.uid) else {
            out.tasks.push(TaskChange {
                uid: t.uid,
                name: t.name.clone(),
                kind: TaskChangeKind::Added,
                finish_shift: 0.0,
                start_shift: 0.0,
                summary: t.summary,
            });
            continue;
        };
        let o = &old.tasks[i];
        let mut fields = vec![];
        for f in Field::for_task(new, t) {
            // a custom field only one version has isn't a change
            if let Field::Custom(name) = &f {
                if !old.custom_fields.iter().any(|c| &c.field == name) {
                    continue;
                }
            }
            if f == Field::Outline {
                // only a new parent counts (a task above being added or removed isn't a move)
                if parent_uid(old, &op, i) == parent_uid(new, &np, j) {
                    continue;
                }
            }
            if value(old, &op, i, &f) != value(new, &np, j, &f) {
                fields.push(FieldChange {
                    label: f.label_in(new),
                    before: show(old, &op, i, &f),
                    after: show(new, &np, j, &f),
                    field: f,
                });
            }
        }
        let finish_shift = days_on(&cal, new, o.finish, t.finish);
        let start_shift = days_on(&cal, new, o.start, t.start);
        if o.percent < 100 && t.percent >= 100 && !t.summary {
            out.completed.push(t.uid);
        }
        if o.percent == 0 && t.percent > 0 && t.percent < 100 && !t.summary {
            out.started.push(t.uid);
        }
        if !fields.is_empty() || finish_shift.abs() >= 0.05 || start_shift.abs() >= 0.05 {
            out.tasks.push(TaskChange {
                uid: t.uid,
                name: t.name.clone(),
                kind: TaskChangeKind::Changed(fields),
                finish_shift,
                start_shift,
                summary: t.summary,
            });
        }
    }
    for t in &old.tasks {
        if !new_idx.contains_key(&t.uid) {
            out.tasks.push(TaskChange {
                uid: t.uid,
                name: t.name.clone(),
                kind: TaskChangeKind::Removed,
                finish_shift: 0.0,
                start_shift: 0.0,
                summary: t.summary,
            });
        }
    }
    let old_res: HashSet<u32> = old.resources.iter().map(|r| r.uid).collect();
    let new_res: HashSet<u32> = new.resources.iter().map(|r| r.uid).collect();
    out.people_added = new
        .resources
        .iter()
        .filter(|r| !old_res.contains(&r.uid))
        .map(|r| r.name.clone())
        .collect();
    out.people_removed = old
        .resources
        .iter()
        .filter(|r| !new_res.contains(&r.uid))
        .map(|r| r.name.clone())
        .collect();
    if !old.tasks.is_empty() {
        out.finish_before = Some(old.finish_date());
    }
    if !new.tasks.is_empty() {
        out.finish_after = Some(new.finish_date());
    }
    if let (Some(a), Some(b)) = (out.finish_before, out.finish_after) {
        out.finish_shift = days_on(&cal, new, a, b);
    }
    out
}

/// A rough size of the edits between two versions (used to find the version two copies
/// started from: the one that needs the fewest edits to reach both).
pub fn distance(a: &Project, b: &Project) -> usize {
    let ai: HashMap<u32, usize> = a
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.uid, i))
        .collect();
    let (ap, bp) = (a.parents(), b.parents());
    let mut d = 0;
    for (j, t) in b.tasks.iter().enumerate() {
        match ai.get(&t.uid) {
            None => d += 3,
            Some(&i) => {
                for f in Field::for_task(b, t) {
                    if value(a, &ap, i, &f) != value(b, &bp, j, &f) {
                        d += 1;
                    }
                }
            }
        }
    }
    let bi: HashSet<u32> = b.tasks.iter().map(|t| t.uid).collect();
    d += 3 * a.tasks.iter().filter(|t| !bi.contains(&t.uid)).count();
    d
}

// ----------------------------------------------------------------------------------------
// Merging
// ----------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    /// They changed a field you didn't touch.
    Theirs,
    /// You both changed the same field differently.
    Conflict,
    /// They added a task.
    Added,
    /// They deleted a task (you didn't change it).
    Removed,
    /// They deleted a task you changed, or changed one you deleted.
    RemoveConflict,
}

#[derive(Clone, Debug)]
pub struct MergeItem {
    pub kind: ItemKind,
    /// The task (UID in their copy, after clashing new UIDs were renumbered).
    pub uid: u32,
    pub task: String,
    pub field: Option<Field>,
    /// What the field is called.
    pub label: String,
    pub mine: String,
    pub theirs: String,
    /// Take their version (the default is on for their changes and off for conflicts).
    pub take: bool,
}

impl MergeItem {
    /// The change in words, e.g. "Duration: 3 days → 5 days".
    pub fn describe(&self) -> String {
        match (&self.kind, &self.field) {
            (ItemKind::Added, _) => "Added in their copy".into(),
            (ItemKind::Removed, _) => "Deleted in their copy".into(),
            (ItemKind::RemoveConflict, _) => self.theirs.clone(),
            (_, Some(_)) => format!("{}: {} → {}", self.label, self.mine, self.theirs),
            _ => String::new(),
        }
    }
}

/// What merging another copy would do, for the person to review before applying.
#[derive(Clone)]
pub struct MergePlan {
    /// Their copy, with any task or resource UIDs that clash with yours renumbered.
    pub theirs: Project,
    pub items: Vec<MergeItem>,
    /// Whether the version both copies started from was known (otherwise every difference
    /// is shown as a conflict and nothing is taken unless chosen).
    pub has_base: bool,
    /// People in their copy that yours doesn't have (UIDs in their copy).
    pub new_people: Vec<u32>,
}

impl MergePlan {
    pub fn conflicts(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i.kind, ItemKind::Conflict | ItemKind::RemoveConflict))
            .count()
    }
}

/// Renumber the tasks and resources that were added separately in both copies under the same
/// UID, so they stay separate. Resources with the same name are taken to be the same person.
fn renumber(base: Option<&Project>, mine: &Project, theirs: &Project) -> Project {
    let mut t = theirs.clone();
    let base_tasks: HashSet<u32> = base.map(|b| b.tasks.iter().map(|x| x.uid).collect()).unwrap_or_default();
    let base_res: HashSet<u32> = base.map(|b| b.resources.iter().map(|x| x.uid).collect()).unwrap_or_default();
    // your people by name (the first one with each name) and by UID
    let mut mine_by_name: HashMap<String, u32> = HashMap::new();
    for m in &mine.resources {
        mine_by_name.entry(m.name.trim().to_ascii_lowercase()).or_insert(m.uid);
    }
    let mine_res: HashSet<u32> = mine.resources.iter().map(|m| m.uid).collect();
    let mine_tasks: HashMap<u32, &str> = mine.tasks.iter().map(|m| (m.uid, m.name.trim())).collect();
    // resources
    let mut res_map: HashMap<u32, u32> = HashMap::new();
    let mut next_res = mine.next_res_uid.max(theirs.next_res_uid).max(
        mine.resources
            .iter()
            .chain(theirs.resources.iter())
            .map(|r| r.uid + 1)
            .max()
            .unwrap_or(1),
    );
    for r in &theirs.resources {
        if let Some(&m) = mine_by_name.get(&r.name.trim().to_ascii_lowercase()) {
            if m != r.uid {
                res_map.insert(r.uid, m);
            }
        } else if !base_res.contains(&r.uid) && mine_res.contains(&r.uid) {
            // a different person under one of your UIDs (added in both copies, or no shared
            // version to tell): give them a new one
            res_map.insert(r.uid, next_res);
            next_res += 1;
        }
    }
    // tasks
    let mut task_map: HashMap<u32, u32> = HashMap::new();
    let mut next = mine.next_uid.max(theirs.next_uid).max(
        mine.tasks
            .iter()
            .chain(theirs.tasks.iter())
            .map(|x| x.uid + 1)
            .max()
            .unwrap_or(1),
    );
    for x in &theirs.tasks {
        if base.is_none() || base_tasks.contains(&x.uid) {
            continue;
        }
        if let Some(&m) = mine_tasks.get(&x.uid) {
            // both added a task with this UID: the same task only if it has the same name
            if m != x.name.trim() {
                task_map.insert(x.uid, next);
                next += 1;
            }
        }
    }
    for r in t.resources.iter_mut() {
        if let Some(&u) = res_map.get(&r.uid) {
            r.uid = u;
        }
    }
    for x in t.tasks.iter_mut() {
        if let Some(&u) = task_map.get(&x.uid) {
            x.uid = u;
        }
        for l in x.preds.iter_mut() {
            if let Some(&u) = task_map.get(&l.pred) {
                l.pred = u;
            }
        }
        for a in x.assignments.iter_mut() {
            if let Some(&u) = res_map.get(&a.res) {
                a.res = u;
            }
        }
    }
    // custom fields are matched by their underlying field ("Number1"); line their values up
    // with yours, adding the ones only they have
    let mut fields = mine.custom_fields.clone();
    for c in &theirs.custom_fields {
        if !fields.iter().any(|f| f.field == c.field) {
            fields.push(c.clone());
        }
    }
    for (i, x) in t.tasks.iter_mut().enumerate() {
        let vals: Vec<String> = fields
            .iter()
            .map(|f| {
                theirs
                    .custom_fields
                    .iter()
                    .position(|c| c.field == f.field)
                    .map(|k| theirs.custom_value(i, k).to_string())
                    .unwrap_or_default()
            })
            .collect();
        x.custom = vals;
    }
    t.custom_fields = fields;
    t.next_uid = next;
    t.next_res_uid = next_res;
    t
}

/// What merging `theirs` into `mine` would do. `base` is the version both copies started
/// from; without it every difference is listed as a conflict.
pub fn plan_merge(base: Option<&Project>, mine: &Project, theirs: &Project) -> MergePlan {
    let theirs = renumber(base, mine, theirs);
    let mut items = vec![];
    let mi: HashMap<u32, usize> = mine
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.uid, i))
        .collect();
    let ti: HashMap<u32, usize> = theirs
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.uid, i))
        .collect();
    let bi: HashMap<u32, usize> = base
        .map(|b| {
            b.tasks
                .iter()
                .enumerate()
                .map(|(i, t)| (t.uid, i))
                .collect()
        })
        .unwrap_or_default();
    let (mp, tp) = (mine.parents(), theirs.parents());
    let bp = base.map(|b| b.parents()).unwrap_or_default();
    // custom fields mine doesn't have yet are compared as empty there
    let mut mine_c = mine.clone();
    for c in &theirs.custom_fields {
        if !mine_c.custom_fields.iter().any(|f| f.field == c.field) {
            mine_c.custom_fields.push(c.clone());
        }
    }
    let mine_v = &mine_c;
    let item = |kind: ItemKind,
                t: &Task,
                field: Option<Field>,
                mine: String,
                theirs: String,
                take: bool| MergeItem {
        kind,
        uid: t.uid,
        task: t.name.clone(),
        label: field.as_ref().map(|f| f.label_in(mine_v)).unwrap_or_default(),
        field,
        mine,
        theirs,
        take,
    };
    for (j, t) in theirs.tasks.iter().enumerate() {
        let b = bi.get(&t.uid).copied();
        match (mi.get(&t.uid).copied(), b) {
            (Some(i), _) => {
                for f in Field::for_task(&theirs, t) {
                    let tv = value(&theirs, &tp, j, &f);
                    let mv = value(mine_v, &mp, i, &f);
                    if tv == mv {
                        continue;
                    }
                    let bv = match (base, b) {
                        (Some(bp_), Some(k)) => {
                            let has = match &f {
                                Field::Custom(n) => bp_.custom_fields.iter().any(|c| &c.field == n),
                                _ => true,
                            };
                            if has {
                                Some(value(bp_, &bp, k, &f))
                            } else {
                                Some(json!(""))
                            }
                        }
                        _ => None,
                    };
                    let (kind, take) = match bv {
                        Some(bv) if bv == tv => continue, // only you changed it
                        Some(bv) if bv == mv => (ItemKind::Theirs, true),
                        _ => (ItemKind::Conflict, false),
                    };
                    items.push(item(
                        kind,
                        t,
                        Some(f.clone()),
                        show(mine_v, &mp, i, &f),
                        show(&theirs, &tp, j, &f),
                        take,
                    ));
                }
            }
            (None, Some(k)) => {
                // you deleted it; did they change it?
                let base = base.unwrap();
                let changed = Field::for_task(&theirs, t)
                    .iter()
                    .any(|f| value(base, &bp, k, f) != value(&theirs, &tp, j, f));
                if changed {
                    items.push(item(
                        ItemKind::RemoveConflict,
                        t,
                        None,
                        "deleted".into(),
                        "You deleted this task, but they changed it".into(),
                        false,
                    ));
                }
            }
            (None, None) => items.push(item(
                ItemKind::Added,
                t,
                None,
                String::new(),
                String::new(),
                true,
            )),
        }
    }
    for (i, t) in mine.tasks.iter().enumerate() {
        if ti.contains_key(&t.uid) {
            continue;
        }
        match (base, bi.get(&t.uid)) {
            (Some(base), Some(&k)) => {
                let changed = Field::for_task(mine, t)
                    .iter()
                    .any(|f| value(base, &bp, k, f) != value(mine, &mp, i, f));
                if changed {
                    items.push(item(
                        ItemKind::RemoveConflict,
                        t,
                        None,
                        String::new(),
                        "They deleted this task, but you changed it".into(),
                        false,
                    ));
                } else {
                    items.push(item(
                        ItemKind::Removed,
                        t,
                        None,
                        String::new(),
                        String::new(),
                        true,
                    ));
                }
            }
            // you added it (or no base: they don't have it)
            (Some(_), None) => {}
            (None, _) => items.push(item(
                ItemKind::Removed,
                t,
                None,
                String::new(),
                String::new(),
                false,
            )),
        }
    }
    let mine_res: HashSet<u32> = mine.resources.iter().map(|r| r.uid).collect();
    let new_people = theirs
        .resources
        .iter()
        .filter(|r| !mine_res.contains(&r.uid))
        .map(|r| r.uid)
        .collect();
    MergePlan {
        theirs,
        items,
        has_base: base.is_some(),
        new_people,
    }
}

/// Move task `i` (with its subtasks) to sit after `after_uid` (its previous row in their copy)
/// at `level`; with no such row it goes first.
fn move_task(p: &mut Project, uid: u32, after_uid: Option<u32>, level: u32) {
    let Some(i) = p.index_of_uid(uid) else { return };
    let end = p.subtree_end(i);
    let block: Vec<Task> = p.tasks.drain(i..end).collect();
    let delta = level as i64 - block[0].level as i64;
    let at = match after_uid.and_then(|u| p.index_of_uid(u)) {
        Some(k) => k + 1,
        None => 0,
    };
    for (n, mut t) in block.into_iter().enumerate() {
        t.level = (t.level as i64 + delta).max(1) as u32;
        p.tasks.insert(at + n, t);
    }
}

/// Delete the tasks `del`, but not the subtasks of a deleted summary that aren't in `del`
/// (yours they never had, or ones you chose to keep): those move up in its place.
fn delete_keeping_others(p: &mut Project, del: &HashSet<u32>) {
    // levels of the deleted summaries the current row is inside
    let mut deleted_above: Vec<u32> = vec![];
    let mut kept = Vec::with_capacity(p.tasks.len());
    for mut t in std::mem::take(&mut p.tasks) {
        while deleted_above.last().is_some_and(|&l| l >= t.level) {
            deleted_above.pop();
        }
        if del.contains(&t.uid) {
            deleted_above.push(t.level);
            continue;
        }
        t.level = t.level.saturating_sub(deleted_above.len() as u32).max(1);
        kept.push(t);
    }
    p.tasks = kept;
    for t in p.tasks.iter_mut() {
        t.preds.retain(|l| !del.contains(&l.pred));
    }
    p.normalize_levels();
}

/// The merged plan: `mine` with the chosen items of the plan taken from their copy.
pub fn apply_merge(mine: &Project, plan: &MergePlan) -> Project {
    let theirs = &plan.theirs;
    let mut out = mine.clone();
    // custom fields they have that you don't
    for c in &theirs.custom_fields {
        if !out.custom_fields.iter().any(|f| f.field == c.field) {
            out.custom_fields.push(c.clone());
        }
    }
    // people they added (only those someone uses or who are new altogether)
    for uid in &plan.new_people {
        if let Some(r) = theirs.resources.iter().find(|r| r.uid == *uid) {
            out.resources.push(r.clone());
        }
    }
    let taken: Vec<&MergeItem> = plan.items.iter().filter(|i| i.take).collect();
    // deletions first
    let del: HashSet<u32> = taken
        .iter()
        .filter(|i| {
            i.kind == ItemKind::Removed
                || (i.kind == ItemKind::RemoveConflict && theirs.index_of_uid(i.uid).is_none())
        })
        .map(|i| i.uid)
        .collect();
    delete_keeping_others(&mut out, &del);
    // tasks they added (and deleted ones of yours they kept), in their order
    let tp = theirs.parents();
    let to_add: HashSet<u32> = taken
        .iter()
        .filter(|i| i.kind == ItemKind::Added || i.kind == ItemKind::RemoveConflict)
        .map(|i| i.uid)
        .collect();
    let mut in_out: HashSet<u32> = out.tasks.iter().map(|t| t.uid).collect();
    for (j, t) in theirs.tasks.iter().enumerate() {
        if !to_add.contains(&t.uid) || in_out.contains(&t.uid) {
            continue;
        }
        // after the nearest row above it in their copy that the merged plan has
        let mut k = j;
        let mut at = 0;
        while k > 0 {
            k -= 1;
            if !in_out.contains(&theirs.tasks[k].uid) {
                continue;
            }
            if let Some(x) = out.index_of_uid(theirs.tasks[k].uid) {
                // after that row's subtree unless this task belongs inside it
                at = if tp[j].is_some_and(|pp| theirs.tasks[pp].uid == theirs.tasks[k].uid)
                    || theirs.tasks[k].level < t.level
                {
                    x + 1
                } else {
                    out.subtree_end(x)
                };
                break;
            }
        }
        let mut nt = t.clone();
        nt.assignments
            .retain(|a| out.resources.iter().any(|r| r.uid == a.res));
        in_out.insert(nt.uid);
        out.tasks.insert(at, nt);
    }
    // field changes (rows don't move until the moves at the end)
    let out_ix: HashMap<u32, usize> = out.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
    let their_ix: HashMap<u32, usize> = theirs.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
    let mut moves = vec![];
    for it in &taken {
        let Some(f) = &it.field else { continue };
        let (Some(&i), Some(&j)) = (out_ix.get(&it.uid), their_ix.get(&it.uid)) else {
            continue;
        };
        if *f == Field::Outline {
            let after = (0..j)
                .rev()
                .map(|k| theirs.tasks[k].uid)
                .find(|u| out_ix.contains_key(u) && *u != it.uid);
            moves.push((it.uid, after, theirs.tasks[j].level));
            continue;
        }
        if matches!(f, Field::Percent | Field::ActualStart | Field::ActualFinish) {
            // progress comes as a whole: their % complete with their actual dates, so a task
            // isn't left at 60% with no actual start
            let (o, th) = (&mut out.tasks[i], &theirs.tasks[j]);
            o.percent = th.percent;
            o.actual_start = th.actual_start;
            o.actual_finish = th.actual_finish;
            continue;
        }
        let v = value(theirs, &tp, j, f);
        set(&mut out, i, f, &v);
    }
    for (uid, after, level) in moves {
        move_task(&mut out, uid, after, level);
    }
    // links to tasks that are gone
    let uids: HashSet<u32> = out.tasks.iter().map(|t| t.uid).collect();
    for t in out.tasks.iter_mut() {
        t.preds
            .retain(|l| uids.contains(&l.pred) && l.pred != t.uid);
    }
    out.next_uid = out
        .next_uid
        .max(theirs.next_uid)
        .max(out.tasks.iter().map(|t| t.uid + 1).max().unwrap_or(1));
    out.next_res_uid = out
        .next_res_uid
        .max(theirs.next_res_uid)
        .max(out.resources.iter().map(|r| r.uid + 1).max().unwrap_or(1));
    out.normalize_levels();
    // a link that now makes a loop is dropped rather than leaving a plan that can't be scheduled
    out.schedule();
    if out.cycle_warning {
        for it in taken.iter().filter(|i| i.field == Some(Field::Preds)) {
            if let Some(i) = out.index_of_uid(it.uid) {
                let mine_preds = mine
                    .index_of_uid(it.uid)
                    .map(|k| mine.tasks[k].preds.clone())
                    .unwrap_or_default();
                out.tasks[i].preds = mine_preds;
            }
        }
        out.schedule();
    }
    out
}

/// Take every change from their copy (what "Take all of theirs" does).
pub fn take_all(plan: &mut MergePlan, take: bool) {
    for i in plan.items.iter_mut() {
        i.take = take;
    }
}

/// The version among `candidates` both copies most likely started from: the one that needs
/// the fewest edits to reach both. `None` if none is close to either.
pub fn guess_base<'a>(
    candidates: &'a [Project],
    mine: &Project,
    theirs: &Project,
) -> Option<&'a Project> {
    let best = candidates
        .iter()
        .map(|c| (distance(c, mine) + distance(c, theirs), c))
        .min_by_key(|x| x.0)?;
    // the copies must share tasks with it at all
    let their_uids: HashSet<u32> = theirs.tasks.iter().map(|x| x.uid).collect();
    let shared = best.1.tasks.iter().any(|t| their_uids.contains(&t.uid));
    if !shared && !best.1.tasks.is_empty() {
        return None;
    }
    Some(best.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn plan() -> Project {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        p
    }

    fn leaf(p: &Project, n: usize) -> usize {
        (0..p.tasks.len())
            .filter(|&i| !p.tasks[i].summary)
            .nth(n)
            .unwrap()
    }

    #[test]
    fn three_way_merge_takes_both_sides() {
        let base = plan();
        let (i, k) = (leaf(&base, 0), leaf(&base, 2));
        let mut mine = base.clone();
        mine.tasks[i].name = "Mine renamed".into();
        let mut theirs = base.clone();
        theirs.set_percent(k, 60);
        theirs.tasks[k].notes = "from them".into();
        // both add a task with the same new UID
        let u1 = mine.alloc_uid();
        mine.tasks.push(Task::new(u1, "My new task", 480));
        let u2 = theirs.alloc_uid();
        assert_eq!(u1, u2);
        theirs.tasks.push(Task::new(u2, "Their new task", 960));
        mine.schedule();
        theirs.schedule();
        let mp = plan_merge(Some(&base), &mine, &theirs);
        assert_eq!(mp.conflicts(), 0, "{:?}", mp.items);
        let out = apply_merge(&mine, &mp);
        assert_eq!(out.tasks[i].name, "Mine renamed");
        assert_eq!(out.tasks[k].percent, 60);
        assert_eq!(out.tasks[k].notes, "from them");
        assert!(out.tasks.iter().any(|t| t.name == "My new task"));
        let theirs_new = out
            .tasks
            .iter()
            .find(|t| t.name == "Their new task")
            .unwrap();
        assert_ne!(theirs_new.uid, u1);
        let uids: HashSet<u32> = out.tasks.iter().map(|t| t.uid).collect();
        assert_eq!(uids.len(), out.tasks.len());
        assert!(out.next_uid > theirs_new.uid);
    }

    #[test]
    fn your_tasks_survive_a_summary_they_deleted() {
        let base = plan();
        let s = (0..base.tasks.len()).find(|&i| base.tasks[i].summary).unwrap();
        let child = s + 1;
        let (s_uid, child_uid) = (base.tasks[s].uid, base.tasks[child].uid);
        // you change a subtask and add one; they delete the whole summary
        let mut mine = base.clone();
        mine.tasks[child].duration += 480;
        let uid = mine.alloc_uid();
        let mut t = Task::new(uid, "My new subtask", 480);
        t.level = base.tasks[child].level;
        mine.tasks.insert(child + 1, t);
        mine.schedule();
        let mut theirs = base.clone();
        theirs.delete_rows(&[s]);
        theirs.schedule();
        let mp = plan_merge(Some(&base), &mine, &theirs);
        let out = apply_merge(&mine, &mp);
        assert!(out.index_of_uid(s_uid).is_none(), "the summary they deleted goes");
        assert!(out.index_of_uid(child_uid).is_some(), "the subtask you changed stays (a conflict, kept by default)");
        assert!(out.tasks.iter().any(|t| t.name == "My new subtask"));
    }

    #[test]
    fn different_people_under_one_uid_stay_apart_without_a_base() {
        let start = plan();
        let mut mine = start.clone();
        let u = mine.alloc_res_uid();
        mine.resources.push(Resource::new(u, "Alex"));
        let mut theirs = start.clone();
        let v = theirs.alloc_res_uid();
        assert_eq!(u, v);
        theirs.resources.push(Resource::new(v, "Sam"));
        let tu = theirs.alloc_uid();
        theirs.tasks.push(Task::new(tu, "Sam's task", 480));
        let k = theirs.tasks.len() - 1;
        theirs.set_assignments(k, &[(v, 1.0)]);
        theirs.schedule();
        let mut mp = plan_merge(None, &mine, &theirs);
        for it in mp.items.iter_mut() {
            it.take = it.kind == ItemKind::Added;
        }
        let out = apply_merge(&mine, &mp);
        let alex = out.resources.iter().find(|r| r.name == "Alex").unwrap().uid;
        let sam = out.resources.iter().find(|r| r.name == "Sam").expect("Sam is added").uid;
        assert_ne!(alex, sam);
        let t = out.tasks.iter().find(|t| t.name == "Sam's task").unwrap();
        assert_eq!(t.assignments.iter().map(|a| a.res).collect::<Vec<_>>(), vec![sam]);
    }

    #[test]
    fn taking_their_progress_brings_its_actual_start() {
        let base = plan();
        let k = (0..base.tasks.len())
            .find(|&i| !base.tasks[i].summary && base.tasks[i].actual_start.is_none())
            .unwrap();
        let mine = base.clone();
        let mut theirs = base.clone();
        theirs.set_percent(k, 60);
        theirs.schedule();
        assert!(theirs.tasks[k].actual_start.is_some());
        let mut mp = plan_merge(Some(&base), &mine, &theirs);
        // take their % complete but not the actual start
        for it in mp.items.iter_mut() {
            it.take = it.field == Some(Field::Percent);
        }
        let out = apply_merge(&mine, &mp);
        let t = &out.tasks[out.index_of_uid(base.tasks[k].uid).unwrap()];
        assert_eq!(t.percent, 60);
        assert_eq!(t.actual_start, theirs.tasks[k].actual_start);
    }
}
