//! Comparing two versions of a plan, and merging changes from another copy.
//!
//! Tasks and resources are matched by UID (like Microsoft Project). `compare` lists changes in
//! plain words; `plan_merge` and `apply_merge` perform a three-way merge given a common base.

use crate::model::*;
use chrono::{NaiveDateTime, Timelike};
use std::collections::{HashMap, HashSet};

/// A task field that people edit (computed dates are compared separately, as moves).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Field {
    Name, Duration, Percent, Mode, ManualStart, Constraint, Deadline, Milestone,
    Preds, People, Notes, Priority, ActualStart, ActualFinish, TaskType, Calendar,
    Custom(String), Outline,
}

impl Field {
    /// Everyday name of the field.
    pub fn label(&self) -> String {
        match self {
            Self::Name => "Name", Self::Duration => "Duration", Self::Percent => "% complete",
            Self::Mode => "Scheduling", Self::ManualStart => "Manual start", Self::Constraint => "Constraint",
            Self::Deadline => "Deadline", Self::Milestone => "Milestone", Self::Preds => "Comes after",
            Self::People => "People", Self::Notes => "Notes", Self::Priority => "Priority",
            Self::ActualStart => "Actual start", Self::ActualFinish => "Actual finish",
            Self::TaskType => "Task type", Self::Calendar => "Task calendar",
            Self::Outline => "Place in the outline", Self::Custom(f) => return f.clone(),
        }.into()
    }

    /// The label as `p` calls it: a custom field by its column name ("Best case (days)").
    pub fn label_in(&self, p: &Project) -> String {
        match self {
            Self::Custom(f) => p.custom_fields.iter().find(|c| &c.field == f && !c.name.is_empty()).map_or_else(|| f.clone(), |c| c.name.clone()),
            _ => self.label(),
        }
    }

    fn for_task(p: &Project, t: &Task) -> Vec<Field> {
        let mut v = vec![Self::Name, Self::Notes, Self::Outline, Self::Mode, Self::ManualStart, Self::Constraint, Self::Deadline, Self::Preds, Self::Priority];
        if !t.summary { v.extend([Self::Duration, Self::Percent, Self::Milestone, Self::People, Self::ActualStart, Self::ActualFinish, Self::TaskType, Self::Calendar]); }
        v.extend(p.custom_fields.iter().map(|c| Self::Custom(c.field.clone())));
        v
    }
}

#[derive(PartialEq, Eq)]
enum Val {
    Str(String), Int(i64), Bool(bool), OptU32(Option<u32>), Dt(Option<NaiveDateTime>),
    Constraint(ConstraintType, Option<NaiveDateTime>), TaskType(TaskType, bool),
    Outline(u32, u32), Preds(Vec<(u32, i64, i64)>), People(Vec<(u32, i64)>),
}

fn min_dt(v: Option<NaiveDateTime>) -> Option<NaiveDateTime> { v.and_then(|d| d.date().and_hms_opt(d.hour(), d.minute(), 0)) }
fn parent_uid(p: &Project, parents: &[Option<usize>], i: usize) -> u32 { parents[i].map_or(0, |k| p.tasks[k].uid) }
fn custom_val<'a>(p: &'a Project, i: usize, name: &str) -> &'a str {
    p.custom_fields.iter().position(|c| c.field == name).map_or("", |k| p.custom_value(i, k))
}

fn value(p: &Project, parents: &[Option<usize>], i: usize, f: &Field) -> Val {
    let t = &p.tasks[i];
    match f {
        Field::Name => Val::Str(t.name.trim().to_string()),
        Field::Duration => Val::Int(t.duration),
        Field::Percent => Val::Int(t.percent as i64),
        Field::Mode => Val::Bool(t.mode == TaskMode::Manual),
        Field::ManualStart => Val::Dt((t.mode == TaskMode::Manual).then(|| min_dt(t.manual_start)).flatten()),
        Field::Constraint => match t.constraint_kind() { ConstraintType::Asap => Val::Constraint(ConstraintType::Asap, None), k => Val::Constraint(k, min_dt(t.constraint)) },
        Field::Deadline => Val::Dt(min_dt(t.deadline)),
        Field::Milestone => Val::Bool(t.milestone),
        Field::Preds => { let mut l: Vec<_> = t.preds.iter().map(|l| (l.pred, l.kind.to_ms(), l.lag)).collect(); l.sort(); Val::Preds(l) }
        Field::People => { let mut a: Vec<_> = t.assignments.iter().map(|a| (a.res, (a.units * 1000.0).round() as i64)).collect(); a.sort(); Val::People(a) }
        Field::Notes => Val::Str(t.notes.trim().replace("\r\n", "\n")),
        Field::Priority => Val::Int(t.priority as i64),
        Field::ActualStart => Val::Dt(min_dt(t.actual_start)),
        Field::ActualFinish => Val::Dt(min_dt(t.actual_finish)),
        Field::TaskType => Val::TaskType(t.task_type, t.effort_driven),
        Field::Calendar => Val::OptU32(t.calendar),
        Field::Custom(name) => Val::Str(custom_val(p, i, name).trim().to_string()),
        Field::Outline => Val::Outline(parent_uid(p, parents, i), t.level),
    }
}

fn show(p: &Project, parents: &[Option<usize>], i: usize, f: &Field) -> String {
    let t = &p.tasks[i];
    let date = |d: Option<NaiveDateTime>| d.map_or_else(|| "none".into(), fmt_date);
    match f {
        Field::Name => t.name.clone(),
        Field::Duration => p.fmt_dur(t.duration),
        Field::Percent => format!("{}%", t.percent),
        Field::Mode => (if t.mode == TaskMode::Manual { "manual" } else { "automatic" }).into(),
        Field::ManualStart => date(t.manual_start),
        Field::Constraint => match t.constraint_kind() { ConstraintType::Asap => "none".into(), k => format!("{} {}", k.label(), date(t.constraint)) },
        Field::Deadline => date(t.deadline),
        Field::Milestone => (if t.milestone { "yes" } else { "no" }).into(),
        Field::Preds => {
            let names: Vec<_> = t.preds.iter().filter_map(|l| p.index_of_uid(l.pred)).map(|k| format!("\"{}\"", p.tasks[k].name)).collect();
            if names.is_empty() { "nothing".into() } else { names.join(", ") }
        }
        Field::People => match p.resource_names(t) { s if s.is_empty() => "nobody".into(), s => s },
        Field::Notes => match t.notes.trim() { "" => "empty".into(), s => crate::easy::short_name(s.lines().next().unwrap_or("")) },
        Field::Priority => t.priority.to_string(),
        Field::ActualStart => date(t.actual_start),
        Field::ActualFinish => date(t.actual_finish),
        Field::TaskType => t.task_type.label().into(),
        Field::Calendar => t.calendar.and_then(|c| p.calendar_by_uid(c)).map_or_else(|| "project calendar".into(), |c| c.name.clone()),
        Field::Custom(name) => match custom_val(p, i, name) { "" => "empty".into(), v => v.to_string() },
        Field::Outline => parents[i].map_or_else(|| "top level".into(), |k| format!("under \"{}\"", p.tasks[k].name)),
    }
}

fn copy_field(src: &Project, si: usize, dst: &mut Project, di: usize, f: &Field) {
    let th = &src.tasks[si];
    match f {
        Field::People => dst.set_assignments(di, &th.assignments.iter().map(|a| (a.res, (a.units * 1000.0).round() / 1000.0)).collect::<Vec<_>>()),
        Field::Custom(name) => if let Some(k) = dst.custom_fields.iter().position(|c| &c.field == name) { dst.set_custom_value(di, k, custom_val(src, si, name).trim().to_string()); },
        Field::Name => dst.tasks[di].name = th.name.trim().to_string(),
        Field::Duration => dst.tasks[di].duration = th.duration,
        Field::Mode => dst.tasks[di].mode = th.mode,
        Field::ManualStart => dst.tasks[di].manual_start = (th.mode == TaskMode::Manual).then(|| min_dt(th.manual_start)).flatten(),
        Field::Constraint => {
            let o = &mut dst.tasks[di];
            (o.constraint_type, o.constraint) = match th.constraint_kind() { ConstraintType::Asap => (ConstraintType::Asap, None), k => (k, min_dt(th.constraint)) };
        }
        Field::Deadline => dst.tasks[di].deadline = min_dt(th.deadline),
        Field::Milestone => dst.tasks[di].milestone = th.milestone,
        Field::Preds => dst.tasks[di].preds = th.preds.clone(),
        Field::Notes => dst.tasks[di].notes = th.notes.trim().replace("\r\n", "\n"),
        Field::Priority => dst.tasks[di].priority = th.priority,
        Field::TaskType => { let o = &mut dst.tasks[di]; (o.task_type, o.effort_driven) = (th.task_type, th.effort_driven); }
        Field::Calendar => dst.tasks[di].calendar = th.calendar,
        Field::Percent | Field::ActualStart | Field::ActualFinish | Field::Outline => {}
    }
}

// --- Comparing ---

#[derive(Clone, Debug, PartialEq)]
pub struct FieldChange { pub field: Field, pub label: String, pub before: String, pub after: String }

#[derive(Clone, Debug, PartialEq)]
pub enum TaskChangeKind { Added, Removed, Changed(Vec<FieldChange>) }

#[derive(Clone, Debug, PartialEq)]
pub struct TaskChange {
    pub uid: u32, pub name: String, pub kind: TaskChangeKind,
    pub finish_shift: f64, pub start_shift: f64, pub summary: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub tasks: Vec<TaskChange>, pub people_added: Vec<String>, pub people_removed: Vec<String>,
    pub finish_before: Option<NaiveDateTime>, pub finish_after: Option<NaiveDateTime>,
    pub finish_shift: f64, pub completed: Vec<u32>, pub started: Vec<u32>,
}

impl Comparison {
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty() && self.people_added.is_empty() && self.people_removed.is_empty() && self.finish_shift.abs() < 0.05
    }
    pub fn count(&self, f: impl Fn(&TaskChange) -> bool) -> usize { self.tasks.iter().filter(|c| f(c)).count() }
    /// One line saying what changed, e.g. "3 tasks changed, 1 added · finish 2 days later".
    pub fn headline(&self) -> String {
        let n = |k: usize, w: &str| (k > 0).then(|| format!("{k} task{} {w}", if k == 1 { "" } else { "s" }));
        let mut parts: Vec<String> = [
            n(self.count(|c| matches!(c.kind, TaskChangeKind::Changed(_))), "changed"),
            n(self.count(|c| c.kind == TaskChangeKind::Added), "added"),
            n(self.count(|c| c.kind == TaskChangeKind::Removed), "removed"),
        ].into_iter().flatten().collect();
        if !self.people_added.is_empty() { parts.push(format!("{} added", self.people_added.join(", "))); }
        let mut s = if parts.is_empty() { "No changes to tasks".into() } else { parts.join(", ") };
        if self.finish_shift.abs() >= 0.05 { s.push_str(&format!(" · finish {}", shift_words(self.finish_shift))); }
        s
    }
}

/// "2 days later", "half a day earlier", "unchanged".
pub fn shift_words(days: f64) -> String {
    let a = days.abs();
    if a < 0.05 { return "unchanged".into(); }
    let amount = if (a - 0.5).abs() < 0.05 { "half a day".into() }
    else if (a - 1.0).abs() < 0.05 { "1 day".into() }
    else if a.fract().abs() < 0.05 || a.fract() > 0.95 { format!("{} days", a.round()) }
    else { format!("{a:.1} days") };
    format!("{amount} {}", if days > 0.0 { "later" } else { "earlier" })
}

/// Working days from `a` to `b` on the project calendar (negative when `b` is earlier).
pub fn work_days(p: &Project, a: NaiveDateTime, b: NaiveDateTime) -> f64 { days_on(&p.calendar(), p, a, b) }
fn days_on(cal: &crate::calendar::Cal, p: &Project, a: NaiveDateTime, b: NaiveDateTime) -> f64 {
    cal.work_between(a, b) as f64 / p.minutes_per_day.max(1) as f64
}

/// What changed from `old` to `new`. Both should be scheduled.
pub fn compare(old: &Project, new: &Project) -> Comparison {
    let mut out = Comparison::default();
    let (old_idx, new_idx, op, np, cal) = (old.rows_by_uid(), new.rows_by_uid(), old.parents(), new.parents(), new.calendar());
    let tc = |t: &Task, kind, start_shift, finish_shift| TaskChange {
        uid: t.uid, name: t.name.clone(), kind, finish_shift, start_shift, summary: t.summary,
    };
    for (j, t) in new.tasks.iter().enumerate() {
        let Some(&i) = old_idx.get(&t.uid) else { out.tasks.push(tc(t, TaskChangeKind::Added, 0.0, 0.0)); continue; };
        let (o, mut fields) = (&old.tasks[i], vec![]);
        for f in Field::for_task(new, t) {
            if let Field::Custom(name) = &f { if !old.custom_fields.iter().any(|c| &c.field == name) { continue; } }
            if f == Field::Outline && parent_uid(old, &op, i) == parent_uid(new, &np, j) { continue; }
            if value(old, &op, i, &f) != value(new, &np, j, &f) {
                fields.push(FieldChange { label: f.label_in(new), before: show(old, &op, i, &f), after: show(new, &np, j, &f), field: f });
            }
        }
        let (finish_shift, start_shift) = (days_on(&cal, new, o.finish, t.finish), days_on(&cal, new, o.start, t.start));
        if !t.summary {
            if o.percent < 100 && t.percent >= 100 { out.completed.push(t.uid); }
            if o.percent == 0 && t.percent > 0 && t.percent < 100 { out.started.push(t.uid); }
        }
        if !fields.is_empty() || finish_shift.abs() >= 0.05 || start_shift.abs() >= 0.05 {
            out.tasks.push(tc(t, TaskChangeKind::Changed(fields), start_shift, finish_shift));
        }
    }
    for t in &old.tasks { if !new_idx.contains_key(&t.uid) { out.tasks.push(tc(t, TaskChangeKind::Removed, 0.0, 0.0)); } }
    let old_res: HashSet<u32> = old.resources.iter().map(|r| r.uid).collect();
    let new_res: HashSet<u32> = new.resources.iter().map(|r| r.uid).collect();
    out.people_added = new.resources.iter().filter(|r| !old_res.contains(&r.uid)).map(|r| r.name.clone()).collect();
    out.people_removed = old.resources.iter().filter(|r| !new_res.contains(&r.uid)).map(|r| r.name.clone()).collect();
    out.finish_before = (!old.tasks.is_empty()).then(|| old.finish_date());
    out.finish_after = (!new.tasks.is_empty()).then(|| new.finish_date());
    if let (Some(a), Some(b)) = (out.finish_before, out.finish_after) { out.finish_shift = days_on(&cal, new, a, b); }
    out
}

/// Rough edit distance between two versions (used to find the closest common base).
pub fn distance(a: &Project, b: &Project) -> usize {
    let (ai, ap, bp) = (a.rows_by_uid(), a.parents(), b.parents());
    let d: usize = b.tasks.iter().enumerate().map(|(j, t)| match ai.get(&t.uid) {
        None => 3,
        Some(&i) => Field::for_task(b, t).iter().filter(|f| value(a, &ap, i, f) != value(b, &bp, j, f)).count(),
    }).sum();
    let bi: HashSet<u32> = b.tasks.iter().map(|t| t.uid).collect();
    d + 3 * a.tasks.iter().filter(|t| !bi.contains(&t.uid)).count()
}

// --- Merging ---

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind { Theirs, Conflict, Added, Removed, RemoveConflict }

#[derive(Clone, Debug)]
pub struct MergeItem {
    pub kind: ItemKind, pub uid: u32, pub task: String, pub field: Option<Field>,
    pub label: String, pub mine: String, pub theirs: String, pub take: bool,
}

impl MergeItem {
    fn new(kind: ItemKind, t: &Task, field: Option<Field>, label: String, mine: String, theirs: String, take: bool) -> Self { Self { kind, uid: t.uid, task: t.name.clone(), field, label, mine, theirs, take } }
    fn task(kind: ItemKind, t: &Task, mine: &str, theirs: &str, take: bool) -> Self { Self::new(kind, t, None, String::new(), mine.into(), theirs.into(), take) }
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
pub struct MergePlan { pub theirs: Project, pub items: Vec<MergeItem>, pub has_base: bool, pub new_people: Vec<u32> }
impl MergePlan {
    pub fn conflicts(&self) -> usize { self.items.iter().filter(|i| matches!(i.kind, ItemKind::Conflict | ItemKind::RemoveConflict)).count() }
}

fn merge_custom_fields(dst: &mut Vec<CustomField>, src: &[CustomField]) { for c in src { if !dst.iter().any(|f| f.field == c.field) { dst.push(c.clone()); } } }
fn next_id(a: u32, b: u32, used: impl Iterator<Item = u32>) -> u32 { a.max(b).max(used.map(|u| u + 1).max().unwrap_or(1)) }

/// Renumber clashing new task/resource UIDs in `theirs`; match resources by name.
fn renumber(base: Option<&Project>, mine: &Project, theirs: &Project) -> Project {
    let mut t = theirs.clone();
    let base_tasks: HashSet<u32> = base.map(|b| b.tasks.iter().map(|x| x.uid).collect()).unwrap_or_default();
    let base_res: HashSet<u32> = base.map(|b| b.resources.iter().map(|x| x.uid).collect()).unwrap_or_default();
    let mut mine_by_name = HashMap::new();
    for m in &mine.resources { mine_by_name.entry(m.name.trim().to_ascii_lowercase()).or_insert(m.uid); }
    let mine_res: HashSet<u32> = mine.resources.iter().map(|m| m.uid).collect();
    let mine_tasks: HashMap<u32, &str> = mine.tasks.iter().map(|m| (m.uid, m.name.trim())).collect();
    let (mut res_map, mut task_map) = (HashMap::new(), HashMap::new());
    let mut next_res = next_id(mine.next_res_uid, theirs.next_res_uid, mine.resources.iter().chain(&theirs.resources).map(|r| r.uid));
    for r in &theirs.resources {
        if let Some(&m) = mine_by_name.get(&r.name.trim().to_ascii_lowercase()) {
            if m != r.uid { res_map.insert(r.uid, m); }
        } else if !base_res.contains(&r.uid) && mine_res.contains(&r.uid) {
            res_map.insert(r.uid, next_res); next_res += 1;
        }
    }
    let mut next = next_id(mine.next_uid, theirs.next_uid, mine.tasks.iter().chain(&theirs.tasks).map(|x| x.uid));
    if base.is_some() {
        for x in &theirs.tasks {
            if !base_tasks.contains(&x.uid) && mine_tasks.get(&x.uid).is_some_and(|&m| m != x.name.trim()) {
                task_map.insert(x.uid, next); next += 1;
            }
        }
    }
    let remap = |m: &HashMap<u32, u32>, u: &mut u32| if let Some(&v) = m.get(u) { *u = v; };
    for r in &mut t.resources { remap(&res_map, &mut r.uid); }
    for x in &mut t.tasks {
        remap(&task_map, &mut x.uid);
        for l in &mut x.preds { remap(&task_map, &mut l.pred); }
        for a in &mut x.assignments { remap(&res_map, &mut a.res); }
    }
    let mut fields = mine.custom_fields.clone();
    merge_custom_fields(&mut fields, &theirs.custom_fields);
    for (i, x) in t.tasks.iter_mut().enumerate() {
        x.custom = fields.iter().map(|f| custom_val(theirs, i, &f.field).to_string()).collect();
    }
    (t.custom_fields, t.next_uid, t.next_res_uid) = (fields, next, next_res);
    t
}

/// What merging `theirs` into `mine` would do. Without `base`, every difference is a conflict.
pub fn plan_merge(base: Option<&Project>, mine: &Project, theirs: &Project) -> MergePlan {
    let theirs = renumber(base, mine, theirs);
    let mut items = vec![];
    let (mi, ti, bi) = (mine.rows_by_uid(), theirs.rows_by_uid(), base.map(Project::rows_by_uid).unwrap_or_default());
    let (mp, tp, bp) = (mine.parents(), theirs.parents(), base.map(Project::parents).unwrap_or_default());
    let mut mine_c = mine.clone();
    merge_custom_fields(&mut mine_c.custom_fields, &theirs.custom_fields);
    let mine_v = &mine_c;
    let diff = |p1: &Project, pp1: &[Option<usize>], i1, p2: &Project, pp2: &[Option<usize>], i2, t: &Task| {
        Field::for_task(p2, t).iter().any(|f| value(p1, pp1, i1, f) != value(p2, pp2, i2, f))
    };
    for (j, t) in theirs.tasks.iter().enumerate() {
        let b = bi.get(&t.uid).copied();
        match (mi.get(&t.uid).copied(), b) {
            (Some(i), _) => for f in Field::for_task(&theirs, t) {
                let (tv, mv) = (value(&theirs, &tp, j, &f), value(mine_v, &mp, i, &f));
                if tv == mv { continue; }
                let (kind, take) = match base.zip(b).map(|(bp_, k)| value(bp_, &bp, k, &f)) {
                    Some(bv) if bv == tv => continue,
                    Some(bv) if bv == mv => (ItemKind::Theirs, true),
                    _ => (ItemKind::Conflict, false),
                };
                items.push(MergeItem::new(kind, t, Some(f.clone()), f.label_in(mine_v), show(mine_v, &mp, i, &f), show(&theirs, &tp, j, &f), take));
            },
            (None, Some(k)) if diff(base.unwrap(), &bp, k, &theirs, &tp, j, t) =>
                items.push(MergeItem::task(ItemKind::RemoveConflict, t, "deleted", "You deleted this task, but they changed it", false)),
            (None, Some(_)) => {}
            (None, None) => items.push(MergeItem::task(ItemKind::Added, t, "", "", true)),
        }
    }
    for (i, t) in mine.tasks.iter().enumerate() {
        if ti.contains_key(&t.uid) { continue; }
        match (base, bi.get(&t.uid)) {
            (Some(base), Some(&k)) if diff(base, &bp, k, mine, &mp, i, t) =>
                items.push(MergeItem::task(ItemKind::RemoveConflict, t, "", "They deleted this task, but you changed it", false)),
            (Some(_), Some(_)) => items.push(MergeItem::task(ItemKind::Removed, t, "", "", true)),
            (Some(_), None) => {}
            (None, _) => items.push(MergeItem::task(ItemKind::Removed, t, "", "", false)),
        }
    }
    let mine_res: HashSet<u32> = mine.resources.iter().map(|r| r.uid).collect();
    let new_people = theirs.resources.iter().filter(|r| !mine_res.contains(&r.uid)).map(|r| r.uid).collect();
    MergePlan { theirs, items, has_base: base.is_some(), new_people }
}

fn move_task(p: &mut Project, uid: u32, after_uid: Option<u32>, level: u32) {
    let Some(i) = p.index_of_uid(uid) else { return };
    let end = p.subtree_end(i);
    let block: Vec<Task> = p.tasks.drain(i..end).collect();
    let delta = level as i64 - block[0].level as i64;
    let at = after_uid.and_then(|u| p.index_of_uid(u)).map_or(0, |k| k + 1);
    for (n, mut t) in block.into_iter().enumerate() {
        t.level = (t.level as i64 + delta).max(1) as u32;
        p.tasks.insert(at + n, t);
    }
}

/// Delete `del`, promoting any kept subtasks of a deleted summary up in its place.
fn delete_keeping_others(p: &mut Project, del: &HashSet<u32>) {
    let (mut deleted_above, mut kept) = (Vec::<u32>::new(), Vec::with_capacity(p.tasks.len()));
    for mut t in std::mem::take(&mut p.tasks) {
        while deleted_above.last().is_some_and(|&l| l >= t.level) { deleted_above.pop(); }
        if del.contains(&t.uid) { deleted_above.push(t.level); continue; }
        t.level = t.level.saturating_sub(deleted_above.len() as u32).max(1);
        kept.push(t);
    }
    p.tasks = kept;
    for t in &mut p.tasks { t.preds.retain(|l| !del.contains(&l.pred)); }
    p.normalize_levels();
}

/// The merged plan: `mine` with the chosen items of the plan taken from their copy.
pub fn apply_merge(mine: &Project, plan: &MergePlan) -> Project {
    let (theirs, mut out) = (&plan.theirs, mine.clone());
    merge_custom_fields(&mut out.custom_fields, &theirs.custom_fields);
    for uid in &plan.new_people {
        if let Some(r) = theirs.resources.iter().find(|r| r.uid == *uid) { out.resources.push(r.clone()); }
    }
    let taken: Vec<&MergeItem> = plan.items.iter().filter(|i| i.take).collect();
    let del: HashSet<u32> = taken.iter().filter(|i| i.kind == ItemKind::Removed || (i.kind == ItemKind::RemoveConflict && theirs.index_of_uid(i.uid).is_none())).map(|i| i.uid).collect();
    delete_keeping_others(&mut out, &del);
    let tp = theirs.parents();
    let to_add: HashSet<u32> = taken.iter().filter(|i| matches!(i.kind, ItemKind::Added | ItemKind::RemoveConflict)).map(|i| i.uid).collect();
    let mut in_out: HashSet<u32> = out.tasks.iter().map(|t| t.uid).collect();
    for (j, t) in theirs.tasks.iter().enumerate() {
        if !to_add.contains(&t.uid) || in_out.contains(&t.uid) { continue; }
        let at = (0..j).rev().filter(|&k| in_out.contains(&theirs.tasks[k].uid)).find_map(|k| {
            let x = out.index_of_uid(theirs.tasks[k].uid)?;
            Some(if tp[j].is_some_and(|pp| theirs.tasks[pp].uid == theirs.tasks[k].uid) || theirs.tasks[k].level < t.level { x + 1 } else { out.subtree_end(x) })
        }).unwrap_or(0);
        let mut nt = t.clone();
        nt.assignments.retain(|a| out.resources.iter().any(|r| r.uid == a.res));
        in_out.insert(nt.uid);
        out.tasks.insert(at, nt);
    }
    let (out_ix, their_ix, mut moves) = (out.rows_by_uid(), theirs.rows_by_uid(), vec![]);
    for it in &taken {
        let Some(f) = &it.field else { continue };
        let (Some(&i), Some(&j)) = (out_ix.get(&it.uid), their_ix.get(&it.uid)) else { continue };
        if *f == Field::Outline {
            let after = (0..j).rev().map(|k| theirs.tasks[k].uid).find(|u| out_ix.contains_key(u) && *u != it.uid);
            moves.push((it.uid, after, theirs.tasks[j].level));
        } else if matches!(f, Field::Percent | Field::ActualStart | Field::ActualFinish) {
            let (o, th) = (&mut out.tasks[i], &theirs.tasks[j]);
            (o.percent, o.actual_start, o.actual_finish) = (th.percent, th.actual_start, th.actual_finish);
        } else { copy_field(theirs, j, &mut out, i, f); }
    }
    for (uid, after, level) in moves { move_task(&mut out, uid, after, level); }
    let uids: HashSet<u32> = out.tasks.iter().map(|t| t.uid).collect();
    for t in &mut out.tasks { t.preds.retain(|l| uids.contains(&l.pred) && l.pred != t.uid); }
    out.next_uid = next_id(out.next_uid, theirs.next_uid, out.tasks.iter().map(|t| t.uid));
    out.next_res_uid = next_id(out.next_res_uid, theirs.next_res_uid, out.resources.iter().map(|r| r.uid));
    out.normalize_levels(); out.schedule();
    if out.cycle_warning {
        for it in taken.iter().filter(|i| i.field == Some(Field::Preds)) {
            if let Some(i) = out.index_of_uid(it.uid) { out.tasks[i].preds = mine.index_of_uid(it.uid).map(|k| mine.tasks[k].preds.clone()).unwrap_or_default(); }
        }
        out.schedule();
    }
    out
}

/// Take every change from their copy (what "Take all of theirs" does).
pub fn take_all(plan: &mut MergePlan, take: bool) { for i in &mut plan.items { i.take = take; } }

/// The candidate both copies most likely started from (fewest edits to reach both).
pub fn guess_base<'a>(candidates: &'a [Project], mine: &Project, theirs: &Project) -> Option<&'a Project> {
    let best = candidates.iter().map(|c| (distance(c, mine) + distance(c, theirs), c)).min_by_key(|x| x.0)?;
    let their_uids: HashSet<u32> = theirs.tasks.iter().map(|x| x.uid).collect();
    if !best.1.tasks.is_empty() && !best.1.tasks.iter().any(|t| their_uids.contains(&t.uid)) { return None; }
    Some(best.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn plan() -> Project { let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap()); p.schedule(); p }
    fn leaf(p: &Project, n: usize) -> usize { (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).nth(n).unwrap() }

    #[test]
    fn three_way_merge_takes_both_sides() {
        let base = plan();
        let (i, k) = (leaf(&base, 0), leaf(&base, 2));
        let (mut mine, mut theirs) = (base.clone(), base.clone());
        mine.tasks[i].name = "Mine renamed".into();
        theirs.set_percent(k, 60); theirs.tasks[k].notes = "from them".into();
        let (u1, u2) = (mine.alloc_uid(), theirs.alloc_uid());
        assert_eq!(u1, u2);
        mine.tasks.push(Task::new(u1, "My new task", 480));
        theirs.tasks.push(Task::new(u2, "Their new task", 960));
        mine.schedule(); theirs.schedule();
        let mp = plan_merge(Some(&base), &mine, &theirs);
        assert_eq!(mp.conflicts(), 0, "{:?}", mp.items);
        let out = apply_merge(&mine, &mp);
        assert_eq!(out.tasks[i].name, "Mine renamed");
        assert_eq!(out.tasks[k].percent, 60);
        assert_eq!(out.tasks[k].notes, "from them");
        assert!(out.tasks.iter().any(|t| t.name == "My new task"));
        let theirs_new = out.tasks.iter().find(|t| t.name == "Their new task").unwrap();
        assert_ne!(theirs_new.uid, u1);
        assert_eq!(out.tasks.iter().map(|t| t.uid).collect::<HashSet<_>>().len(), out.tasks.len());
        assert!(out.next_uid > theirs_new.uid);
    }

    #[test]
    fn your_tasks_survive_a_summary_they_deleted() {
        let base = plan();
        let s = (0..base.tasks.len()).find(|&i| base.tasks[i].summary).unwrap();
        let (child, s_uid, child_uid) = (s + 1, base.tasks[s].uid, base.tasks[s + 1].uid);
        let (mut mine, mut theirs) = (base.clone(), base.clone());
        mine.tasks[child].duration += 480;
        let uid = mine.alloc_uid();
        let mut t = Task::new(uid, "My new subtask", 480);
        t.level = base.tasks[child].level;
        mine.tasks.insert(child + 1, t);
        theirs.delete_rows(&[s]);
        mine.schedule(); theirs.schedule();
        let out = apply_merge(&mine, &plan_merge(Some(&base), &mine, &theirs));
        assert!(out.index_of_uid(s_uid).is_none(), "the summary they deleted goes");
        assert!(out.index_of_uid(child_uid).is_some(), "the subtask you changed stays (a conflict, kept by default)");
        assert!(out.tasks.iter().any(|t| t.name == "My new subtask"));
    }

    #[test]
    fn different_people_under_one_uid_stay_apart_without_a_base() {
        let start = plan();
        let (mut mine, mut theirs) = (start.clone(), start.clone());
        let (u, v) = (mine.alloc_res_uid(), theirs.alloc_res_uid());
        assert_eq!(u, v);
        mine.resources.push(Resource::new(u, "Alex"));
        theirs.resources.push(Resource::new(v, "Sam"));
        let tu = theirs.alloc_uid();
        theirs.tasks.push(Task::new(tu, "Sam's task", 480));
        let k = theirs.tasks.len() - 1;
        theirs.set_assignments(k, &[(v, 1.0)]);
        theirs.schedule();
        let mut mp = plan_merge(None, &mine, &theirs);
        for it in &mut mp.items { it.take = it.kind == ItemKind::Added; }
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
        let k = (0..base.tasks.len()).find(|&i| !base.tasks[i].summary && base.tasks[i].actual_start.is_none()).unwrap();
        let (mine, mut theirs) = (base.clone(), base.clone());
        theirs.set_percent(k, 60); theirs.schedule();
        assert!(theirs.tasks[k].actual_start.is_some());
        let mut mp = plan_merge(Some(&base), &mine, &theirs);
        for it in &mut mp.items { it.take = it.field == Some(Field::Percent); }
        let out = apply_merge(&mine, &mp);
        let t = &out.tasks[out.index_of_uid(base.tasks[k].uid).unwrap()];
        assert_eq!(t.percent, 60);
        assert_eq!(t.actual_start, theirs.tasks[k].actual_start);
    }
}
