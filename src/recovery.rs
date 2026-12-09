//! "Get back on track": ways to make a late plan meet a date.
//!
//! Starting from the task (or the whole project) that has to be done by a date, PlanDeck walks
//! back along the links that decide its dates and tries the changes a project manager would
//! try by hand: start a task before the one it waits for has finished, drop a wait between two
//! tasks, let a task with a pinned date start as soon as it can, or add someone who is free at
//! the time to share a task's work. Each change is tried on a copy of the plan. The best ones
//! are combined one at a time until the date is met, then any change the result doesn't need
//! is left out again. The odds of each option come from the forecast (`forecast.rs`).
//!
//! Every change is made in fields Microsoft Project has (links and lag, constraints,
//! assignments and durations), so the plan still opens there.

use crate::diff::work_days;
use crate::forecast::{self, Spread};
use crate::model::*;
use chrono::{NaiveDate, NaiveDateTime};
use std::collections::HashSet;

/// What has to be done by when: a task (summary or not), or the whole project.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    pub task: Option<u32>,
    pub by: NaiveDateTime,
    /// Today, when known: no change may plan unfinished work before it.
    pub today: Option<NaiveDate>,
}

impl Goal {
    /// The whole project by the end of `day`.
    pub fn project_by(p: &Project, day: NaiveDate) -> Goal {
        Goal { task: None, by: p.calendar().day_end(day), today: None }
    }

    /// Task `uid` by `by`.
    pub fn task_by(uid: u32, by: NaiveDateTime) -> Goal {
        Goal { task: Some(uid), by, today: None }
    }

    /// The same goal, as of `today`.
    pub fn as_of(mut self, today: NaiveDate) -> Goal {
        self.today = Some(today);
        self
    }

    /// When the goal is done in this (scheduled) plan.
    pub fn finish_in(&self, p: &Project) -> NaiveDateTime {
        match self.task.and_then(|u| p.index_of_uid(u)) {
            Some(i) => p.tasks[i].finish,
            None => p.finish_date(),
        }
    }

    /// Working days the goal is late in this plan (0 when it's on time).
    pub fn late_days(&self, p: &Project) -> f64 {
        work_days(p, self.by, self.finish_in(p)).max(0.0)
    }

    /// "the project" or "\"Launch\"".
    pub fn what(&self, p: &Project) -> String {
        match self.task.and_then(|u| p.index_of_uid(u)) {
            Some(i) => format!("\"{}\"", p.tasks[i].name),
            None => "the project".into(),
        }
    }
}

/// The goal worth fixing first: the earliest deadline the plan misses; else the baseline
/// finish when the plan has slipped past it; else the project a week sooner than planned.
pub fn default_goal(p: &Project) -> Goal {
    let missed = p
        .tasks
        .iter()
        .filter(|t| t.percent < 100 && t.deadline_missed())
        .min_by_key(|t| t.deadline);
    if let Some(t) = missed {
        return Goal::task_by(t.uid, t.deadline.unwrap_or(t.finish));
    }
    let finish = p.finish_date();
    if let Some(bf) = p.tasks.iter().filter_map(|t| t.baseline.map(|b| b.1)).max() {
        if work_days(p, bf, finish) >= 0.5 {
            return Goal::project_by(p, bf.date());
        }
    }
    let week_sooner = p.calendar().sub(finish, 5 * p.minutes_per_day.max(1));
    Goal::project_by(p, week_sooner.date())
}

/// One change to the plan.
#[derive(Clone, Debug, PartialEq)]
pub enum Move {
    /// Give the finish-to-start link from `pred` to `owner` this lag (a lead, below 0), so
    /// `owner` starts when `pred` is `share` percent done.
    Overlap { owner: u32, pred: u32, lag: i64, share: u8 },
    /// Set the lag of the link from `pred` to `owner` to nothing.
    CutLag { owner: u32, pred: u32 },
    /// Free the task's pinned date: "as soon as possible" again, or, when that would be in
    /// the past, "start no earlier than" `from` (today).
    Unpin { task: u32, from: Option<NaiveDateTime> },
    /// Add a person to the task; the work left is shared, so the task gets shorter.
    Help { task: u32, res: u32, units: f64 },
}

impl Move {
    /// How much could go wrong, for ranking: about how many days of gain it's worth.
    fn risk(&self, p: &Project) -> f64 {
        match self {
            Move::CutLag { .. } => 0.2,
            Move::Unpin { .. } => 0.4,
            Move::Overlap { share, .. } => {
                if *share >= 75 {
                    0.5
                } else {
                    1.0
                }
            }
            Move::Help { task, res, .. } => {
                if same_group(p, *task, *res) {
                    0.5
                } else {
                    0.8
                }
            }
        }
    }

    /// The link or task it changes; two changes to the same thing aren't combined.
    fn target(&self) -> (u32, u32, bool) {
        match self {
            Move::Overlap { owner, pred, .. } | Move::CutLag { owner, pred } => (*owner, *pred, true),
            Move::Unpin { task, .. } => (*task, 0, false),
            Move::Help { task, res, .. } => (*task, *res, false),
        }
    }

    fn same_target(&self, o: &Move) -> bool {
        match (self, o) {
            (Move::Help { task: a, .. }, Move::Help { task: b, .. }) => a == b,
            (Move::Help { .. }, _) | (_, Move::Help { .. }) => false,
            _ => self.target() == o.target(),
        }
    }

    pub fn is_help(&self) -> bool {
        matches!(self, Move::Help { .. })
    }
    pub fn is_overlap(&self) -> bool {
        matches!(self, Move::Overlap { .. })
    }
}

fn same_group(p: &Project, task: u32, res: u32) -> bool {
    let Some(r) = p.res_by_uid(res) else { return false };
    let Some(i) = p.index_of_uid(task) else { return false };
    !r.group.is_empty()
        && p.tasks[i]
            .assignments
            .iter()
            .filter_map(|a| p.res_by_uid(a.res))
            .any(|o| o.group == r.group)
}

/// Make the change. Returns false when it no longer applies.
pub fn apply(p: &mut Project, m: &Move) -> bool {
    match m {
        Move::Overlap { owner, pred, lag, .. } => set_lag(p, *owner, *pred, *lag),
        Move::CutLag { owner, pred } => set_lag(p, *owner, *pred, 0),
        Move::Unpin { task, from } => {
            let Some(i) = p.index_of_uid(*task) else { return false };
            match from {
                Some(f) => p.set_constraint(i, ConstraintType::Snet, Some(*f)),
                None => p.set_constraint(i, ConstraintType::Asap, None),
            }
            true
        }
        Move::Help { task, res, units } => {
            let Some(i) = p.index_of_uid(*task) else { return false };
            let work_units = work_units(p, i);
            if p.tasks[i].has_resource(*res) || work_units <= 0.0 || *units <= 0.0 {
                return false;
            }
            let t = &p.tasks[i];
            let done = t.actual_duration();
            let left = (t.duration - done) as f64 * work_units / (work_units + units);
            // in half days, rounded up
            let half = (p.minutes_per_day.max(2) / 2) as f64;
            let nd = done + ((left / half).ceil() * half) as i64;
            let kind = t.task_type;
            p.tasks[i].assignments.push(Assignment::new(*res, *units, 0));
            // the work stays with the people (units fixed) while the task gets shorter
            p.tasks[i].task_type = TaskType::FixedUnits;
            p.set_duration(i, nd);
            p.tasks[i].task_type = kind;
            true
        }
    }
}

fn set_lag(p: &mut Project, owner: u32, pred: u32, lag: i64) -> bool {
    let Some(i) = p.index_of_uid(owner) else { return false };
    match p.tasks[i].preds.iter_mut().find(|l| l.pred == pred) {
        Some(l) => {
            l.lag = lag;
            true
        }
        None => false,
    }
}

/// A task that is time passing rather than work: concrete curing, a delivery, a notice
/// period. Starting it before the task it waits for is done, or starting the next task while
/// it runs, makes no sense. That's a task with a fixed duration and nobody on it, or, in a
/// plan where people are given work, any task with nobody on it.
fn is_wait(p: &Project, i: usize, people: bool) -> bool {
    let t = &p.tasks[i];
    work_units_of(p, t) <= 0.0 && (people || t.task_type == TaskType::FixedDuration)
}

/// Units of the work resources on task `i`.
fn work_units(p: &Project, i: usize) -> f64 {
    work_units_of(p, &p.tasks[i])
}

fn work_units_of(p: &Project, t: &Task) -> f64 {
    t.assignments
        .iter()
        .filter(|a| p.res_by_uid(a.res).is_some_and(|r| r.kind == ResKind::Work))
        .map(|a| a.units)
        .sum()
}

/// One change of an option, in words.
#[derive(Clone, Debug)]
pub struct Step {
    pub mv: Move,
    /// What to do.
    pub what: String,
    /// What to watch out for.
    pub watch: String,
    /// Working days it's worth in its option: how much later the goal is done without it.
    /// Changes can depend on each other (two chains of tasks that finish together only gain
    /// once both are shortened), so these don't have to add up to the option's gain.
    pub gain_days: f64,
    /// For a change that gains no time itself: what the other changes would do without it
    /// ("give Sam two things to do at once"). Empty otherwise.
    pub needed: String,
}

impl Step {
    /// "worth 2 working days", or why a change that gains no time is needed.
    pub fn worth(&self) -> String {
        if self.gain_days < 0.01 && !self.needed.is_empty() {
            format!("needed with the others: without it, they would {}", self.needed)
        } else {
            format!("worth {}", days_words(self.gain_days))
        }
    }
}

/// A way to get back on track: one or more changes and where they leave the plan.
#[derive(Clone, Debug)]
pub struct Fix {
    pub title: String,
    pub steps: Vec<Step>,
    /// The plan with the changes made (scheduled).
    pub plan: Project,
    pub finish: NaiveDateTime,
    /// Working days still late (0 when the goal is met).
    pub late_days: f64,
    /// Working days gained.
    pub gain_days: f64,
    /// Extra cost (from people added; may be negative when cheaper people help).
    pub extra_cost: f64,
    /// Chance of meeting the goal, once worked out.
    pub odds: Option<f64>,
}

impl Fix {
    pub fn meets(&self) -> bool {
        self.late_days <= 0.0
    }
    pub fn moves(&self) -> Vec<Move> {
        self.steps.iter().map(|s| s.mv.clone()).collect()
    }
}

/// What the recovery planner found.
#[derive(Clone, Debug)]
pub struct Rescue {
    pub goal: Goal,
    /// "the project" or the task's name in quotes.
    pub goal_name: String,
    /// When the goal is done now.
    pub finish: NaiveDateTime,
    pub late_days: f64,
    /// Chance of meeting the goal as the plan stands, once worked out.
    pub odds: Option<f64>,
    /// Options, best first.
    pub fixes: Vec<Fix>,
    /// How many single changes were tried.
    pub tried: usize,
    /// The search stopped at `SEARCH_WORK` before trying everything (a large plan): there
    /// may be better options than these.
    pub cut_short: bool,
    /// Unfinished tasks that should have finished before today (see `count_overdue`), when
    /// the goal knows today. Their work is still planned in the past, so every date here is
    /// earlier than it can really be.
    pub overdue: usize,
    /// Changes that would have brought the goal in but were turned down, by why ("give Sam
    /// two things to do at once", with the first two tasks found) and how many; most first.
    /// They show what holds the plan back.
    pub held_back: Vec<(Clash, usize)>,
    /// The same changes one by one, most gain first.
    pub held: Vec<Held>,
}

/// A change that would bring the goal in on its own, turned down because of what else it does.
#[derive(Clone, Debug)]
pub struct Held {
    /// "Start \"Test\" when \"Build\" is 50% done, instead of after it finishes".
    pub what: String,
    pub gain_days: f64,
    pub clash: Clash,
}

impl Rescue {
    pub fn on_track(&self) -> bool {
        self.late_days <= 0.0
    }

    /// The best option doesn't make the date either.
    pub fn none_meets(&self) -> bool {
        !self.on_track() && !self.fixes.iter().any(|f| f.meets())
    }
}

/// Unfinished tasks that should have finished before `today`.
pub fn count_overdue(p: &Project, today: NaiveDate) -> usize {
    p.tasks.iter().filter(|t| !t.summary && t.percent < 100 && t.finish.date() < today).count()
}

/// A warning for a plan whose unfinished work is still planned in the past.
pub fn overdue_note(n: usize) -> Option<String> {
    let what = match n {
        0 => return None,
        1 => "1 unfinished task should have finished before today".to_string(),
        _ => format!("{n} unfinished tasks should have finished before today"),
    };
    Some(format!("{what}, so these dates are sooner than the work can really be done. Update their progress and dates first."))
}

/// What held back changes that would have helped: "Held back 6 changes that would bring it
/// in sooner, because they would give Burak two things to do at once (5, such as \"Test 1\"
/// and \"Test 2\") or plan \"Docs\" before today (1)."
pub fn held_back_note(r: &Rescue) -> Option<String> {
    let total: usize = r.held_back.iter().map(|h| h.1).sum();
    if total == 0 {
        return None;
    }
    let several = r.held_back.len() > 1;
    let mut why: Vec<String> = r
        .held_back
        .iter()
        .take(3)
        .map(|(c, n)| match (several, c.which.is_empty()) {
            (true, true) => format!("{} ({n})", c.why),
            (true, false) => format!("{} ({n}, such as {})", c.why, c.which),
            (false, true) => c.why.clone(),
            (false, false) => format!("{} (such as {})", c.why, c.which),
        })
        .collect();
    if r.held_back.len() > 3 {
        why.push("other reasons".into());
    }
    let list = match why.len() {
        1 => why[0].clone(),
        n => format!("{} or {}", why[..n - 1].join(", "), why[n - 1]),
    };
    let changes = if total == 1 { "1 change that would bring it in sooner, because it".to_string() } else { format!("{total} changes that would bring it in sooner, because they") };
    Some(format!("Held back {changes} would {list}."))
}

/// "$1,096.00 extra" or "$240.00 less"; empty when it costs the same.
pub fn cost_words(c: f64, currency: &str) -> String {
    if c >= 0.5 {
        format!("{} extra", money(c, currency))
    } else if c <= -0.5 {
        format!("{} less", money(-c, currency))
    } else {
        String::new()
    }
}

// ---------------------------------------------------------------------------------------
// Finding what to change
// ---------------------------------------------------------------------------------------

/// Tasks that decide when the goal is done, and the links between them that bind (the
/// successor's date is exactly what the link allows). Links are (owner index, link index).
fn driving(p: &Project, goal: &Goal) -> (Vec<usize>, Vec<(usize, usize)>) {
    let parents = p.parents();
    let leaves_at = |i: usize, finish_side: bool| -> Vec<usize> {
        let end = p.subtree_end(i);
        (i + 1..end)
            .filter(|&j| !p.tasks[j].summary)
            .filter(|&j| {
                if finish_side {
                    p.tasks[j].finish == p.tasks[i].finish
                } else {
                    p.tasks[j].start == p.tasks[i].start
                }
            })
            .collect()
    };
    let mut todo: Vec<usize> = match goal.task.and_then(|u| p.index_of_uid(u)) {
        Some(i) if p.tasks[i].summary => leaves_at(i, true),
        Some(i) => vec![i],
        None => {
            let f = p.finish_date();
            (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary && p.tasks[i].finish == f).collect()
        }
    };
    let mut seen: HashSet<usize> = HashSet::new();
    let mut tasks = vec![];
    let mut links = vec![];
    let mut seen_links: HashSet<(usize, usize)> = HashSet::new();
    while let Some(i) = todo.pop() {
        if !seen.insert(i) || p.tasks[i].percent >= 100 {
            continue;
        }
        tasks.push(i);
        let t = &p.tasks[i];
        // a task that has started, or is placed by hand, doesn't wait for anything any more
        if t.actual_start.is_some() || t.mode == TaskMode::Manual {
            continue;
        }
        let cal = p.task_calendar(t);
        let mut chain = vec![i];
        let mut j = parents[i];
        while let Some(k) = j {
            chain.push(k);
            j = parents[k];
        }
        for &ci in &chain {
            for (k, l) in p.tasks[ci].preds.iter().enumerate() {
                let Some(pi) = p.index_of_uid(l.pred) else { continue };
                let pt = &p.tasks[pi];
                let anchor = match l.kind {
                    LinkType::FS | LinkType::FF => pt.finish,
                    LinkType::SS | LinkType::SF => pt.start,
                };
                let implied = cal.add(anchor, l.lag);
                let at = match l.kind {
                    LinkType::FS | LinkType::SS => t.start,
                    LinkType::FF | LinkType::SF => t.finish,
                };
                if cal.work_between(implied, at).abs() > 1 {
                    continue;
                }
                if seen_links.insert((ci, k)) {
                    links.push((ci, k));
                }
                let finish_side = matches!(l.kind, LinkType::FS | LinkType::FF);
                if pt.summary {
                    todo.extend(leaves_at(pi, finish_side));
                } else {
                    todo.push(pi);
                }
            }
        }
    }
    (tasks, links)
}

/// Changes worth trying on plan `p` (scheduled) for the goal.
fn candidates(p: &Project, goal: &Goal) -> Vec<Move> {
    let (tasks, links) = driving(p, goal);
    let mpd = p.minutes_per_day.max(1);
    let people = p.tasks.iter().any(|t| !t.summary && work_units_of(p, t) > 0.0);
    let mut out = vec![];
    for (oi, k) in links {
        let owner = &p.tasks[oi];
        if owner.percent > 0 || owner.actual_start.is_some() {
            continue;
        }
        let l = &owner.preds[k];
        let Some(pi) = p.index_of_uid(l.pred) else { continue };
        let pred = &p.tasks[pi];
        if l.lag > 0 {
            out.push(Move::CutLag { owner: owner.uid, pred: pred.uid });
        }
        // a wait means something has to happen in between (a delivery, drying, an approval):
        // dropping it is its own change, so an overlap is only offered across a link without one
        if l.kind == LinkType::FS
            && l.lag <= 0
            && !pred.summary
            && !pred.is_milestone()
            && pred.percent < 100
            && pred.duration >= mpd
            && !is_wait(p, oi, people)
            && !is_wait(p, pi, people)
        {
            for share in [75u8, 50] {
                let lead = pred.duration * (100 - share as i64) / 100;
                let lead = (lead + 30) / 60 * 60;
                if lead > 0 && -lead < l.lag {
                    out.push(Move::Overlap { owner: owner.uid, pred: pred.uid, lag: -lead, share });
                }
            }
        }
    }
    let work_res: Vec<&Resource> = p
        .resources
        .iter()
        .filter(|r| r.kind == ResKind::Work && r.max_units > 0.0)
        .collect();
    for &i in &tasks {
        let t = &p.tasks[i];
        if t.summary || t.is_milestone() || t.mode == TaskMode::Manual {
            continue;
        }
        if let Some(c) = t.constraint {
            let kind = t.constraint_kind();
            let cal = p.task_calendar(t);
            let binds = match kind {
                ConstraintType::Snet | ConstraintType::Mso => cal.work_between(c, t.start).abs() <= 1 || t.start <= c,
                ConstraintType::Fnet | ConstraintType::Mfo => cal.work_between(c, t.finish).abs() <= 1 || t.finish <= c,
                _ => false,
            };
            if binds && t.actual_start.is_none() {
                // as soon as it can, but not in the past
                let today = goal.today.map(|d| cal.day_start(d));
                let from = today.filter(|&d| d < c && !(kind == ConstraintType::Snet && c <= d));
                out.push(Move::Unpin { task: t.uid, from });
            }
        }
        if t.task_type != TaskType::FixedDuration && t.duration - t.actual_duration() >= mpd && work_units(p, i) > 0.0 {
            // only someone who does this kind of work: from the same group as someone on the
            // task, unless the plan doesn't say who is in which group
            let groups: HashSet<&str> = t
                .assignments
                .iter()
                .filter_map(|a| p.res_by_uid(a.res))
                .filter(|r| !r.group.is_empty())
                .map(|r| r.group.as_str())
                .collect();
            for r in &work_res {
                if !t.has_resource(r.uid) && (groups.is_empty() || groups.contains(r.group.as_str())) {
                    out.push(Move::Help { task: t.uid, res: r.uid, units: r.max_units.min(1.0) });
                }
            }
        }
    }
    out
}

/// A change tried on a copy of the plan.
struct Tried {
    mv: Move,
    plan: Project,
    gain: f64,
}

/// Unfinished tasks (not summaries) that have to be done for the goal: everything for the
/// whole project, else the goal and what it waits for, all the way back.
fn feeding(p: &Project, goal: &Goal) -> Vec<usize> {
    let leaves = |i: usize| -> Vec<usize> {
        if p.tasks[i].summary {
            (i + 1..p.subtree_end(i)).filter(|&j| !p.tasks[j].summary).collect()
        } else {
            vec![i]
        }
    };
    let mut todo = match goal.task.and_then(|u| p.index_of_uid(u)) {
        Some(i) => leaves(i),
        None => (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).collect(),
    };
    let parents = p.parents();
    let mut seen: HashSet<usize> = HashSet::new();
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        let mut j = Some(i);
        while let Some(k) = j {
            for l in &p.tasks[k].preds {
                if let Some(pi) = p.index_of_uid(l.pred) {
                    todo.extend(leaves(pi));
                }
            }
            j = parents[k];
        }
    }
    let mut out: Vec<usize> = seen.into_iter().filter(|&i| p.tasks[i].percent < 100).collect();
    out.sort_unstable();
    out
}

/// Working days the tasks the goal needs finish after its date, added up. When several chains
/// of tasks finish together, shortening one doesn't bring the goal in yet, but it lowers this.
fn pressure(p: &Project, goal: &Goal, feed: &[usize]) -> f64 {
    feed.iter().map(|&i| work_days(p, goal.by, p.tasks[i].finish).max(0.0)).sum()
}

/// Try a change on `base` (scheduled). None when it doesn't help, makes a loop, makes
/// someone do two things at once or makes another deadline missed.
fn try_move(base: &Project, goal: &Goal, m: &Move) -> Option<Tried> {
    try_move_why(base, goal, m).ok()
}

/// `try_move`, and when a change that would bring the goal in is turned down because of what
/// else it does, why ("give Sam two things to do at once").
fn try_move_why(base: &Project, goal: &Goal, m: &Move) -> Result<Tried, Option<Clash>> {
    let mut q = base.clone();
    if !apply(&mut q, m) {
        return Err(None);
    }
    q.schedule();
    if q.cycle_warning && !base.cycle_warning {
        return Err(None);
    }
    let gain = work_days(base, goal.finish_in(&q), goal.finish_in(base));
    if gain < -0.01 {
        return Err(None);
    }
    if gain < 0.01 {
        // no sooner yet; worth keeping only if it shortens one of the chains that decide it
        let feed = feeding(base, goal);
        if pressure(base, goal, &feed) - pressure(&q, goal, &feed) < 0.5 {
            return Err(None);
        }
    }
    if let Move::Help { task, res, .. } = m {
        let i = q.index_of_uid(*task).ok_or(None)?;
        let (s, f) = (q.tasks[i].start, q.tasks[i].finish);
        let busy = q.tasks.iter().enumerate().any(|(j, o)| {
            j != i && !o.summary && o.percent < 100 && o.has_resource(*res) && o.start < f && o.finish > s
        });
        if busy {
            return Err(None);
        }
    }
    if let Some(why) = unsound(base, &q, goal) {
        return Err((gain >= 0.5).then_some(why));
    }
    Ok(Tried { mv: m.clone(), plan: q, gain })
}

/// `q` (changed from `base`, both scheduled) doesn't make a loop of links, miss another
/// deadline, or give someone two things to do at once that they didn't have before: starting
/// a task early is no use when the same person is still busy with the one before it, and a
/// helper added for one task may be needed on another one that a later change moved.
fn keeps_plan_sound(base: &Project, q: &Project, goal: &Goal) -> bool {
    unsound(base, q, goal).is_none()
}

/// What `keeps_plan_sound` finds wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Clash {
    /// What the changes "would" do: "make the links go round in a loop", "make \"Docs\" miss
    /// its deadline", "give Sam two things to do at once".
    pub why: String,
    /// For two things at once, which two: "\"Review 3\" and \"Review 4\"". Empty otherwise.
    pub which: String,
}

impl Clash {
    fn new(why: String) -> Clash {
        Clash { why, which: String::new() }
    }

    /// "give Sam two things to do at once (\"Review 3\" and \"Review 4\")".
    pub fn words(&self) -> String {
        if self.which.is_empty() {
            self.why.clone()
        } else {
            format!("{} ({})", self.why, self.which)
        }
    }
}

/// Each task of `q` with the same task in `base` (None for a task `q` added).
fn pairs<'a>(base: &'a Project, q: &'a Project) -> Vec<(&'a Task, Option<&'a Task>)> {
    if q.tasks.len() == base.tasks.len() && q.tasks.iter().zip(&base.tasks).all(|(a, b)| a.uid == b.uid) {
        return q.tasks.iter().zip(&base.tasks).map(|(a, b)| (a, Some(b))).collect();
    }
    let by_uid: std::collections::HashMap<u32, &Task> = base.tasks.iter().map(|t| (t.uid, t)).collect();
    q.tasks.iter().map(|a| (a, by_uid.get(&a.uid).copied())).collect()
}

fn unsound(base: &Project, q: &Project, goal: &Goal) -> Option<Clash> {
    if q.cycle_warning && !base.cycle_warning {
        return Some(Clash::new("make the links go round in a loop".into()));
    }
    let was: HashSet<u32> = base.tasks.iter().filter(|t| t.overallocated).map(|t| t.uid).collect();
    let pairs = pairs(base, q);
    if let Some(today) = goal.today {
        // work can't be done in the past: a change that pulls unfinished work back before
        // today (freeing a date on a task that waits for nothing, say) gains nothing real
        for &(a, b) in &pairs {
            if a.summary || a.percent >= 100 {
                continue;
            }
            let start_back = a.actual_start.is_none() && b.is_none_or(|b| a.start < b.start) && a.start.date() < today;
            let finish_back = b.is_none_or(|b| a.finish < b.finish) && a.finish.date() < today;
            if start_back || finish_back {
                return Some(Clash::new(format!("plan \"{}\" before today", a.name)));
            }
        }
    }
    for &(a, b) in &pairs {
        if Some(a.uid) != goal.task && a.deadline_missed() && !b.is_some_and(|b| b.deadline_missed()) {
            return Some(Clash::new(format!("make \"{}\" miss its deadline", a.name)));
        }
        if a.overallocated && a.percent < 100 && !was.contains(&a.uid) {
            // who: someone on this task who is also on another task at the same time, and that task
            let other = a.assignments.iter().find_map(|x| {
                q.tasks
                    .iter()
                    .find(|o| o.uid != a.uid && !o.summary && o.overallocated && o.has_resource(x.res) && o.start < a.finish && o.finish > a.start)
                    .map(|o| (x.res, o))
            });
            return Some(match other {
                Some((r, o)) => {
                    // in plan order
                    let (x, y) = if q.index_of_uid(o.uid) < q.index_of_uid(a.uid) { (o, a) } else { (a, o) };
                    Clash {
                        why: format!("give {} two things to do at once", q.res_by_uid(r).map(|r| r.name.as_str()).unwrap_or("someone")),
                        which: format!("\"{}\" and \"{}\"", x.name, y.name),
                    }
                }
                None => Clash::new(format!("give someone on \"{}\" two things to do at once", a.name)),
            });
        }
    }
    None
}

/// Working days of buffer worth aiming for beyond the date, so an option isn't on time only
/// if nothing else slips.
const BUFFER_DAYS: f64 = 2.0;

/// Working days a change has to add to be kept in a plan that already meets its date.
const MIN_GAIN_DAYS: f64 = 1.0;

/// Working days the goal is done before its date (negative when late).
fn spare(p: &Project, goal: &Goal) -> f64 {
    work_days(p, goal.finish_in(p), goal.by)
}

fn score(t: &Tried, need: f64, p: &Project) -> f64 {
    t.gain.min(need) - 0.25 * t.mv.risk(p)
}

/// Partial plans kept at each step of the search: fewer for big plans, where each try takes
/// longer (a 600-task plan takes about a millisecond to schedule).
fn beam_width(p: &Project) -> usize {
    match p.tasks.len() {
        0..=150 => 4,
        151..=400 => 2,
        _ => 1,
    }
}

/// Most changes in one option.
const MAX_STEPS: usize = 6;

/// How good a list of changes is: room before the date (counted up to the buffer), less a
/// little for each change's risk.
fn value(p: &Project, moves: &[Move], room: f64) -> f64 {
    room.min(BUFFER_DAYS) - 0.25 * moves.iter().map(|m| m.risk(p)).sum::<f64>()
}

/// The changes `base` needs to meet the goal. A few partial lists are kept at each step, not
/// just the best one: when two chains of tasks finish together, shortening one of them gains
/// little until the other is shortened too, so the change that looks best on its own can lead
/// nowhere. Then the changes the result doesn't need are left out again.
/// How much a search may do, as changes tried × tasks²: a few seconds (a try costs a little
/// more than the square of the plan's size). Plans of a few hundred tasks never reach it; past
/// it, the best options found so far are given (and `Rescue::cut_short` says so), so a plan with
/// thousands of tasks doesn't keep the search going for minutes.
const SEARCH_WORK: usize = 700_000_000;

/// Changes a search may always try, however large the plan.
const MIN_TRIES: usize = 40;

fn search(base: &Project, goal: &Goal, allow: &dyn Fn(&Move) -> bool, tried: &mut usize, limit: usize) -> Vec<Move> {
    let beam_n = beam_width(base);
    let feed = feeding(base, goal);
    // partial lists are compared on value, and then on how far the tasks behind the goal are
    // from the date, so a list that has shortened one of several tied chains is kept
    let key = |moves: &[Move], plan: &Project, room: f64| value(base, moves, room) - 0.05 * pressure(plan, goal, &feed);
    // (changes, plan with them, room before the date)
    let room0 = spare(base, goal);
    let mut beam: Vec<(Vec<Move>, Project, f64)> = vec![(vec![], base.clone(), room0)];
    let mut best: (f64, Vec<Move>) = (value(base, &[], room0), vec![]);
    for _ in 0..MAX_STEPS {
        let mut next: Vec<(Vec<Move>, Project, f64)> = vec![];
        for (picked, cur, room) in &beam {
            if *room >= BUFFER_DAYS {
                continue;
            }
            for m in candidates(cur, goal) {
                if *tried >= limit {
                    break;
                }
                if !allow(&m) || picked.iter().any(|x| x.same_target(&m)) {
                    continue;
                }
                *tried += 1;
                let Some(t) = try_move(cur, goal, &m) else { continue };
                let mut moves = picked.clone();
                moves.push(t.mv);
                if next.iter().any(|(n, ..)| same_moves(n, &moves)) {
                    continue;
                }
                let r = spare(&t.plan, goal);
                next.push((moves, t.plan, r));
            }
        }
        if next.is_empty() {
            break;
        }
        for (moves, _, room) in &next {
            let v = value(base, moves, *room);
            if v > best.0 {
                best = (v, moves.clone());
            }
        }
        let mut keyed: Vec<(f64, (Vec<Move>, Project, f64))> = next.into_iter().map(|n| (key(&n.0, &n.1, n.2), n)).collect();
        keyed.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut next: Vec<(Vec<Move>, Project, f64)> = keyed.into_iter().map(|(_, n)| n).collect();
        // keep the most room too: a list that is far behind on value may still be the only
        // one that gets there
        if let Some(k) = (0..next.len()).max_by(|&a, &b| next[a].2.total_cmp(&next[b].2)) {
            if k >= beam_n {
                next.swap(k, beam_n - 1);
            }
        }
        next.truncate(beam_n);
        beam = next;
        if *tried >= limit {
            break;
        }
    }
    let mut picked = best.1;
    // the search changes each link once, so it may have overlapped by 75% where 50% does
    // better: try the other ways of making each change
    for k in 0..picked.len() {
        let mut rest = picked.clone();
        rest.remove(k);
        let mut top = value(base, &picked, spare(&with_moves(base, &picked), goal));
        for alt in candidates(&with_moves(base, &rest), goal) {
            if alt == picked[k] || !alt.same_target(&picked[k]) || !allow(&alt) {
                continue;
            }
            // a few more past the limit: this only refines what was found
            if *tried >= limit + limit / 10 {
                break;
            }
            *tried += 1;
            let mut moves = picked.clone();
            moves[k] = alt;
            let q = with_moves(base, &moves);
            if !keeps_plan_sound(base, &q, goal) {
                continue;
            }
            let v = value(base, &moves, spare(&q, goal));
            if v > top + 0.01 {
                top = v;
                picked = moves;
            }
        }
    }
    prune(base, goal, picked)
}

/// Leave out the changes a list doesn't need: ones without which the plan is as safe, and,
/// once the date is met, ones that add less than a day of room. A change is a risk of its own,
/// so half a day of extra room isn't worth, say, cancelling a delivery wait.
fn prune(base: &Project, goal: &Goal, mut picked: Vec<Move>) -> Vec<Move> {
    let mut have = spare(&with_moves(base, &picked), goal);
    let want = have.min(BUFFER_DAYS);
    let mut k = picked.len();
    while k > 0 && picked.len() > 1 {
        k -= 1;
        let mut without = picked.clone();
        without.remove(k);
        let q = with_moves(base, &without);
        if !keeps_plan_sound(base, &q, goal) {
            continue;
        }
        let s = spare(&q, goal);
        if s >= want - 0.01 || (s >= 0.0 && have - s < MIN_GAIN_DAYS - 0.01) {
            picked = without;
            have = s;
        }
    }
    picked
}

/// `base` with these changes made, scheduled.
pub fn with_moves(base: &Project, moves: &[Move]) -> Project {
    let mut q = base.clone();
    for m in moves {
        apply(&mut q, m);
    }
    q.schedule();
    q
}

/// Describe a change made on `before` (scheduled), which gave `after`.
fn describe(before: &Project, after: &Project, m: &Move) -> (String, String) {
    let name = |u: u32| before.index_of_uid(u).map(|i| before.tasks[i].name.clone()).unwrap_or_default();
    match m {
        Move::Overlap { owner, pred, share, .. } => (
            format!("Start \"{}\" when \"{}\" is {share}% done, instead of after it finishes", name(*owner), name(*pred)),
            format!("\"{}\" may need some rework if \"{}\" changes late.", name(*owner), name(*pred)),
        ),
        Move::CutLag { owner, pred } => {
            let link = before.index_of_uid(*owner).and_then(|i| before.tasks[i].preds.iter().find(|l| l.pred == *pred));
            let lag = link.map(|l| before.fmt_lag(l.lag).trim_start_matches('+').to_string()).unwrap_or_default();
            let (a, b) = (name(*pred), name(*owner));
            (
                match link.map(|l| l.kind) {
                    Some(LinkType::SS) => format!("Start \"{b}\" when \"{a}\" starts, instead of {lag} after"),
                    Some(LinkType::FF) => format!("Let \"{b}\" finish when \"{a}\" finishes, instead of {lag} after"),
                    Some(LinkType::SF) => format!("Drop the wait of {lag} between the start of \"{a}\" and the finish of \"{b}\""),
                    _ => format!("Drop the wait of {lag} between \"{a}\" and \"{b}\""),
                },
                "Only if nothing really has to happen in that time, such as a delivery, drying or an approval.".into(),
            )
        }
        Move::Unpin { task, from } => {
            let (kind, date) = before
                .index_of_uid(*task)
                .map(|i| {
                    let t = &before.tasks[i];
                    (t.constraint_kind().label().to_lowercase(), t.constraint.map(|c| c.format("%a %-d %b").to_string()).unwrap_or_default())
                })
                .unwrap_or_default();
            (
                match from {
                    Some(_) => format!("Let \"{}\" start from today (it's set to \"{kind}\" {date})", name(*task)),
                    None => format!("Let \"{}\" start as soon as it can (it's set to \"{kind}\" {date})", name(*task)),
                },
                "Check why that date was set: it may be a delivery or when someone is available.".into(),
            )
        }
        Move::Help { task, res, .. } => {
            let who = before.res_by_uid(*res).map(|r| r.name.clone()).unwrap_or_default();
            let (old, new) = match (before.index_of_uid(*task), after.index_of_uid(*task)) {
                (Some(a), Some(b)) => (before.fmt_dur(before.tasks[a].duration), after.fmt_dur(after.tasks[b].duration)),
                _ => (String::new(), String::new()),
            };
            let group = before.res_by_uid(*res).map(|r| r.group.clone()).unwrap_or_default();
            let fit = if same_group(before, *task, *res) {
                format!("{who} is free then and works in {group}. ")
            } else {
                format!("{who} is free then: check they can do this work. ")
            };
            (
                format!("Add {who} to \"{}\" to share the work: it takes {new} instead of {old}", name(*task)),
                format!("{fit}Someone new needs time to get going, so the gain may be smaller."),
            )
        }
    }
}

fn leaf_cost(p: &Project) -> f64 {
    p.tasks.iter().filter(|t| !t.summary).map(|t| p.task_cost(t)).sum()
}

/// Turn a list of changes into an option, describing each step as it's made.
fn build_fix(base: &Project, goal: &Goal, title: &str, moves: &[Move]) -> Fix {
    let cur = with_moves(base, moves);
    let done = goal.finish_in(&cur);
    let mut steps: Vec<Step> = moves
        .iter()
        .enumerate()
        .map(|(k, m)| {
            let mut rest = moves.to_vec();
            rest.remove(k);
            let without = with_moves(base, &rest);
            let (what, watch) = describe(&without, &cur, m);
            let gain_days = work_days(base, done, goal.finish_in(&without));
            let needed = if gain_days < 0.01 { unsound(base, &without, goal).map(|c| c.words()).unwrap_or_default() } else { String::new() };
            Step { mv: m.clone(), what, watch, gain_days, needed }
        })
        .collect();
    // the one worth most first
    steps.sort_by(|a, b| b.gain_days.total_cmp(&a.gain_days));
    let finish = goal.finish_in(&cur);
    Fix {
        title: title.to_string(),
        steps,
        late_days: goal.late_days(&cur),
        gain_days: work_days(base, finish, goal.finish_in(base)),
        extra_cost: leaf_cost(&cur) - leaf_cost(base),
        finish,
        plan: cur,
        odds: None,
    }
}

/// Find ways to meet the goal. `p` should be scheduled. Doesn't work out the odds (see
/// `add_odds`).
pub fn find(p: &Project, goal: &Goal) -> Rescue {
    find_within(p, goal, SEARCH_WORK)
}

/// `find`, doing at most `work` (see `SEARCH_WORK`).
fn find_within(p: &Project, goal: &Goal, work: usize) -> Rescue {
    let mut base = p.clone();
    base.schedule();
    let finish = goal.finish_in(&base);
    let late = goal.late_days(&base);
    let mut out = Rescue {
        goal: goal.clone(),
        goal_name: goal.what(&base),
        finish,
        late_days: late,
        odds: None,
        fixes: vec![],
        tried: 0,
        overdue: goal.today.map(|d| count_overdue(&base, d)).unwrap_or(0),
        held_back: vec![],
        held: vec![],
        cut_short: false,
    };
    if late <= 0.0 {
        return out;
    }
    let mut tried = 0;
    // each change tried reschedules the plan and follows its driving tasks again, which takes
    // longer the larger the plan, so a large plan gets fewer tries
    let n = base.tasks.len().max(1);
    let limit = (work / (n * n)).max(MIN_TRIES);
    let mut lists: Vec<(String, Vec<Move>)> = vec![];
    let all = search(&base, goal, &|_| true, &mut tried, limit);
    lists.push(("Recommended".into(), all.clone()));
    if all.iter().any(|m| m.is_help()) {
        lists.push(("Without adding people".into(), search(&base, goal, &|m| !m.is_help(), &mut tried, limit)));
    }
    if all.iter().any(|m| m.is_overlap()) {
        lists.push(("Without overlapping tasks".into(), search(&base, goal, &|m| !m.is_overlap(), &mut tried, limit)));
    }
    // single changes that help most on their own
    let need = late + BUFFER_DAYS;
    let mut held: Vec<(Clash, usize)> = vec![];
    let all_singles = candidates(&base, goal);
    // each is tried on its own even when the search used up its share, as far as a little more
    // allows
    let more = limit.saturating_sub(tried).max(limit / 4);
    out.cut_short |= all_singles.len() > more;
    let mut singles: Vec<Tried> = all_singles
        .iter()
        .take(more)
        .filter_map(|m| {
            tried += 1;
            match try_move_why(&base, goal, m) {
                Ok(t) => Some(t),
                Err(why) => {
                    if let Some(why) = why {
                        let q = with_moves(&base, std::slice::from_ref(m));
                        let gain_days = work_days(&base, goal.finish_in(&q), goal.finish_in(&base));
                        out.held.push(Held { what: describe(&base, &q, m).0, gain_days, clash: why.clone() });
                        match held.iter_mut().find(|h| h.0.why == why.why) {
                            Some(h) => h.1 += 1,
                            None => held.push((why, 1)),
                        }
                    }
                    None
                }
            }
        })
        .filter(|t| t.gain >= 0.01)
        .collect();
    held.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.why.cmp(&b.0.why)));
    out.held_back = held;
    out.held.sort_by(|a, b| b.gain_days.total_cmp(&a.gain_days));
    singles.sort_by(|a, b| score(b, need, &base).total_cmp(&score(a, need, &base)));
    // the best way to change each link or task (starting at 75% or 50% done are one option)
    let mut kept: Vec<Move> = vec![];
    singles.retain(|s| {
        let dup = kept.iter().any(|m| m.same_target(&s.mv));
        kept.push(s.mv.clone());
        !dup
    });
    for s in singles.into_iter().take(4) {
        lists.push(("One change".into(), vec![s.mv]));
    }
    let mut seen: Vec<Vec<Move>> = vec![];
    for (mut title, moves) in lists {
        if title == "One change" && moves.len() == 1 {
            title = String::new();
        }
        if moves.is_empty() || seen.iter().any(|s| same_moves(s, &moves)) {
            continue;
        }
        seen.push(moves.clone());
        out.fixes.push(build_fix(&base, goal, &title, &moves));
    }
    // options that meet the goal first, then the ones that get closest; fewer changes first
    out.fixes.sort_by(|a, b| {
        b.meets()
            .cmp(&a.meets())
            .then(a.late_days.total_cmp(&b.late_days))
            .then(a.steps.len().cmp(&b.steps.len()))
    });
    out.fixes.truncate(5);
    out.cut_short |= tried >= limit;
    out.tried = tried;
    out
}

fn same_moves(a: &[Move], b: &[Move]) -> bool {
    a.len() == b.len() && a.iter().all(|m| b.contains(m))
}

/// Runs of the forecast for each option.
pub const ODDS_RUNS: usize = 600;

/// Chance (0–1) that `plan` meets the goal, from the forecast.
pub fn chance(plan: &Project, goal: &Goal, runs: usize) -> f64 {
    match goal.task.and_then(|u| plan.index_of_uid(u)) {
        Some(i) => {
            // the forecast counts deadlines met: make the goal the only one
            let mut q = plan.clone();
            for t in q.tasks.iter_mut() {
                t.deadline = None;
            }
            q.tasks[i].deadline = Some(goal.by);
            let uid = q.tasks[i].uid;
            let f = forecast::run(&q, runs, Spread::Some, |_| true);
            f.deadlines.iter().find(|d| d.uid == uid).map(|d| d.chance).unwrap_or(0.0)
        }
        None => forecast::run(plan, runs, Spread::Some, |_| true).chance_by(goal.by),
    }
}

/// Work out the chance of meeting the goal now and with each option. `progress` gets the
/// share done (0–1).
pub fn add_odds(p: &Project, r: &mut Rescue, runs: usize, mut progress: impl FnMut(f64)) {
    let total = (r.fixes.len() + 1) as f64;
    r.odds = Some(chance(p, &r.goal, runs));
    progress(1.0 / total);
    let goal = r.goal.clone();
    for (k, f) in r.fixes.iter_mut().enumerate() {
        f.odds = Some(chance(&f.plan, &goal, runs));
        progress((k + 2) as f64 / total);
    }
    rank(r);
}

/// Best odds first, in steps of 5 points; among options about as likely, fewer changes and
/// less extra cost first. The first one is the recommendation.
fn rank(r: &mut Rescue) {
    let bucket = |f: &Fix| (f.odds.unwrap_or(0.0) * 20.0).floor() as i64;
    r.fixes.sort_by(|a, b| {
        bucket(b)
            .cmp(&bucket(a))
            .then(b.meets().cmp(&a.meets()))
            // when none is likely to make it, the one that gets closest
            .then(half_days(a.late_days).cmp(&half_days(b.late_days)))
            .then(a.steps.len().cmp(&b.steps.len()))
            .then(a.extra_cost.max(0.0).total_cmp(&b.extra_cost.max(0.0)))
            .then(b.odds.unwrap_or(0.0).total_cmp(&a.odds.unwrap_or(0.0)))
    });
    for (k, f) in r.fixes.iter_mut().enumerate() {
        if k == 0 {
            f.title = "Recommended".into();
        } else if f.title == "Recommended" {
            f.title = String::new();
        }
    }
}

fn half_days(d: f64) -> i64 {
    (d * 2.0).round() as i64
}

/// Make an option's changes in `p` (not rescheduled). Returns how many applied.
pub fn apply_all(p: &mut Project, moves: &[Move]) -> usize {
    moves.iter().filter(|m| apply(p, m)).count()
}

/// Days as words: "1 day", "2.5 days".
pub fn days_words(d: f64) -> String {
    let r = (d * 2.0).round() / 2.0;
    if (r - 1.0).abs() < 1e-9 {
        "1 working day".into()
    } else {
        format!("{} working days", fmt_num(r))
    }
}

/// Short text of the whole result, for the command line and assistants.
/// A note when the search stopped before trying everything.
pub fn cut_short_note(r: &Rescue) -> Option<String> {
    r.cut_short.then(|| format!("The plan is large, so PlanDeck stopped looking after {} changes: there may be better options than these.", r.tried))
}

pub fn text(r: &Rescue, p: &Project) -> String {
    let d = |x: NaiveDateTime| x.format("%a %-d %b %Y").to_string();
    let mut s = String::new();
    let odds = |o: Option<f64>| o.map(|c| format!(" ({})", forecast::odds_words(c))).unwrap_or_default();
    if let Some(n) = overdue_note(r.overdue) {
        s.push_str(&format!("Note: {n}\n\n"));
    }
    if let Some(n) = cut_short_note(r).filter(|_| !r.on_track()) {
        s.push_str(&format!("Note: {n}\n\n"));
    }
    if r.on_track() {
        s.push_str(&format!("{} is on track: done {} for {}{}.\n", cap(&r.goal_name), d(r.finish), d(r.goal.by), odds(r.odds)));
        return s;
    }
    s.push_str(&format!(
        "{} is {} late: done {}, needed by {}{}.\n",
        cap(&r.goal_name),
        days_words(r.late_days),
        d(r.finish),
        d(r.goal.by),
        odds(r.odds)
    ));
    if r.fixes.is_empty() {
        s.push_str("\nNo change PlanDeck can try brings it in. Shorten or remove tasks on the critical path, or move the date.\n");
        if let Some(h) = held_back_note(r) {
            s.push_str(&format!("{h}\n"));
        }
        return s;
    }
    if r.none_meets() {
        if let Some(f) = r.fixes.first() {
            s.push_str(&format!(
                "None of the changes PlanDeck can try gets it done by then. The closest is option A: done {}, {} sooner.\n",
                d(f.finish),
                days_words(f.gain_days)
            ));
        }
    }
    for (k, f) in r.fixes.iter().enumerate() {
        let letter = (b'A' + k as u8) as char;
        let result = if f.meets() {
            "on time".to_string()
        } else {
            format!("still {} late", days_words(f.late_days))
        };
        let cost = match cost_words(f.extra_cost, &p.currency) {
            c if c.is_empty() => c,
            c => format!(", {c}"),
        };
        let title = if f.title.is_empty() { String::new() } else { format!("{}: ", f.title) };
        s.push_str(&format!("\n{letter}. {title}done {} ({result}){}{cost}\n", d(f.finish), odds(f.odds)));
        for st in &f.steps {
            s.push_str(&format!("   - {} ({})\n     {}\n", st.what, st.worth(), st.watch));
        }
    }
    if let Some(h) = held_back_note(r) {
        s.push_str(&format!("\n{h}\n"));
    }
    s
}

/// Everything the planner found, for the assistant: `text` plus each change it held back.
pub fn brief(r: &Rescue, p: &Project) -> String {
    let mut s = text(r, p);
    if !r.held.is_empty() {
        s.push_str("\nThe changes PlanDeck held back, one by one:\n");
        for h in r.held.iter().take(12) {
            s.push_str(&format!("- {} ({} sooner on its own), but it would {}\n", h.what, days_words(h.gain_days), h.clash.words()));
        }
        if r.held.len() > 12 {
            s.push_str(&format!("- and {} more\n", r.held.len() - 12));
        }
    }
    s
}

/// What changes made some other way (the assistant's) do, checked the way the planner checks
/// its own: when the goal is done and what they would break.
#[derive(Clone, Debug)]
pub struct Verdict {
    /// "the project" or the task's name in quotes.
    pub name: String,
    pub now: NaiveDateTime,
    /// Working days sooner (less than 0: later).
    pub sooner: f64,
    /// The date it's needed by, when there is one, and working days it would still be late.
    pub by: Option<NaiveDateTime>,
    pub late_days: f64,
    pub clash: Option<Clash>,
}

/// Check `changed` (both scheduled) against `base` for `goal`; `dated` when the goal's date
/// matters (it came from Get back on track), else only how far it moves.
pub fn judge(base: &Project, changed: &Project, goal: &Goal, dated: bool) -> Verdict {
    // a goal task the changes delete leaves the project
    let mut goal = goal.clone();
    if goal.task.is_some_and(|u| changed.index_of_uid(u).is_none()) {
        goal.task = None;
    }
    let (was, now) = (goal.finish_in(base), goal.finish_in(changed));
    Verdict {
        name: goal.what(changed),
        now,
        sooner: work_days(base, now, was),
        by: dated.then_some(goal.by),
        late_days: goal.late_days(changed),
        clash: unsound(base, changed, &goal),
    }
}

impl Verdict {
    /// "The project would be done Mon 22 Feb 2027, 4 working days sooner (on time)."
    pub fn headline(&self) -> String {
        let d = |x: NaiveDateTime| x.format("%a %-d %b %Y").to_string();
        let moved = if self.sooner >= 0.25 {
            format!("would be done {}, {} sooner", d(self.now), days_words(self.sooner))
        } else if self.sooner <= -0.25 {
            format!("would be done {}, {} later", d(self.now), days_words(-self.sooner))
        } else {
            format!("would still be done {}", d(self.now))
        };
        let date = match self.by {
            Some(by) if self.now <= by => " (on time)".to_string(),
            Some(by) => format!(" (still {} late for {})", days_words(self.late_days), d(by)),
            None => String::new(),
        };
        format!("{} {moved}{date}.", cap(&self.name))
    }

    /// "But they would give Sam two things to do at once (\"A\" and \"B\")."
    pub fn warning(&self) -> Option<String> {
        self.clash.as_ref().map(|c| format!("But they would {}.", c.words()))
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, NaiveDate};
    use LinkType::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    /// Design (5d, Ana) -> Build (10d, Ben) -> Test (5d, Ben), with Cleo free.
    fn chain() -> Project {
        let mut p = Project::new_blank(d("2026-03-02"));
        for (n, g) in [("Ana", "Dev"), ("Ben", "Dev"), ("Cleo", "Dev")] {
            let u = p.alloc_res_uid();
            let mut r = Resource::new(u, n);
            r.group = g.into();
            r.rate = 50.0;
            p.resources.push(r);
        }
        let mut prev = None;
        for (name, days, res) in [("Design", 5, 1), ("Build", 10, 2), ("Test", 5, 2)] {
            let uid = p.alloc_uid();
            let dur = days * DAY_MIN;
            let mut t = Task::new(uid, name, dur);
            t.assignments = vec![Assignment::new(res, 1.0, dur)];
            if let Some(pu) = prev {
                t.preds.push(Link { pred: pu, kind: LinkType::FS, lag: 0 });
            }
            prev = Some(uid);
            p.tasks.push(t);
        }
        p.schedule();
        p
    }

    #[test]
    fn a_search_cut_short_still_gives_its_best_and_says_so() {
        // the first random plan whose search tries more than the fewest
        let mut rng = Rng(11);
        let (p, goal, full) = (0..40)
            .map(|_| {
                let p = random_plan(&mut rng, 30);
                let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(15));
                let full = find(&p, &goal);
                (p, goal, full)
            })
            .find(|(.., full)| full.tried > MIN_TRIES * 3 && !full.fixes.is_empty())
            .unwrap();
        assert!(!full.cut_short && cut_short_note(&full).is_none());
        // no room for more than the fewest tries
        let r = find_within(&p, &goal, 0);
        assert!(r.cut_short, "{} tries", r.tried);
        assert!(r.tried < full.tried && r.tried <= MIN_TRIES * 2, "{} tries", r.tried);
        assert!(text(&r, &p).contains("stopped looking"), "{}", text(&r, &p));
        // what it found is sound: each option's moves give its finish
        for f in &r.fixes {
            let mut q = p.clone();
            apply_all(&mut q, &f.moves());
            q.schedule();
            assert_eq!(q.finish_date(), f.finish);
        }
    }

    #[test]
    fn finds_options_that_meet_the_date_and_keeps_them_minimal() {
        let p = chain();
        // planned to finish Fri 27 Mar; ask for three working days sooner
        let goal = Goal::project_by(&p, d("2026-03-24"));
        assert!((goal.late_days(&p) - 3.0).abs() < 1e-6);
        let r = find(&p, &goal);
        assert!(!r.fixes.is_empty());
        let best = &r.fixes[0];
        assert!(best.meets(), "{}", text(&r, &p));
        assert!(best.plan.finish_date() <= goal.by);
        // one change is enough here, and nothing extra is kept
        assert_eq!(best.steps.len(), 1, "{}", text(&r, &p));
        // applying the moves to the plan gives the same finish
        let mut q = p.clone();
        apply_all(&mut q, &best.moves());
        q.schedule();
        assert_eq!(q.finish_date(), best.finish);
    }

    #[test]
    fn a_helper_must_be_free_and_shares_the_work() {
        let mut p = chain();
        let build = p.tasks[1].uid;
        let m = Move::Help { task: build, res: 3, units: 1.0 };
        let t = try_move(&p, &Goal::project_by(&p, d("2026-03-02")), &m).expect("Cleo is free");
        let i = t.plan.index_of_uid(build).unwrap();
        assert_eq!(t.plan.tasks[i].duration, 5 * DAY_MIN);
        assert_eq!(t.plan.task_work(&t.plan.tasks[i]), 10 * DAY_MIN);
        // once Cleo has other work at the same time, she can't help
        let uid = p.alloc_uid();
        let mut other = Task::new(uid, "Other work", 20 * DAY_MIN);
        other.assignments = vec![Assignment::new(3, 1.0, 20 * DAY_MIN)];
        p.tasks.push(other);
        p.schedule();
        assert!(try_move(&p, &Goal::project_by(&p, d("2026-03-02")), &m).is_none());
    }

    #[test]
    fn waits_and_pinned_dates_are_offered() {
        let mut p = chain();
        p.tasks[1].preds[0].lag = 2 * DAY_MIN;
        let snet = p.calendar().day_start(d("2026-04-01"));
        p.set_constraint(2, ConstraintType::Snet, Some(snet));
        p.schedule();
        let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(1));
        let c = candidates(&p, &goal);
        let test = p.tasks[2].uid;
        assert!(c.contains(&Move::Unpin { task: test, from: None }), "{c:?}");
        // the wait isn't driving while the pinned date is; after unpinning it is
        let mut q = p.clone();
        apply(&mut q, &Move::Unpin { task: test, from: None });
        q.schedule();
        let c2 = candidates(&q, &goal);
        assert!(c2.contains(&Move::CutLag { owner: p.tasks[1].uid, pred: p.tasks[0].uid }), "{c2:?}");
    }

    #[test]
    fn the_default_goal_is_a_missed_deadline_or_else_the_baseline() {
        // the sample has slipped past its baseline but still meets its deadline
        let mut p = Project::sample(d("2026-03-16"));
        let g = default_goal(&p).as_of(d("2026-03-16"));
        assert_eq!(g.task, None);
        let bf = p.tasks.iter().filter_map(|t| t.baseline.map(|b| b.1)).max().unwrap();
        assert_eq!(g.by.date(), bf.date());
        let r = find(&p, &g);
        assert!(r.fixes.iter().any(|f| f.meets()), "{}", text(&r, &p));
        // with a deadline it misses, that comes first
        let last = p.tasks.len() - 1;
        p.tasks[last].deadline = Some(p.tasks[last].finish - Duration::days(3));
        p.schedule();
        let g = default_goal(&p).as_of(d("2026-03-16"));
        assert_eq!(g.task, Some(p.tasks[last].uid));
    }

    /// The sample plan, as of a fixed day.
    fn sample() -> Project {
        Project::sample(d("2026-12-08"))
    }

    fn uid(p: &Project, name: &str) -> u32 {
        p.tasks.iter().find(|t| t.name == name).unwrap().uid
    }

    #[test]
    fn an_overlap_never_hides_a_dropped_wait() {
        // "Install network and phones" waits 2 days for the equipment to arrive
        let p = sample();
        let (install, order) = (uid(&p, "Install network and phones"), uid(&p, "Order network equipment"));
        let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(7));
        let c = candidates(&p, &goal);
        assert!(c.contains(&Move::CutLag { owner: install, pred: order }), "{c:?}");
        assert!(!c.iter().any(|m| matches!(m, Move::Overlap { owner, pred, .. } if *owner == install && *pred == order)), "{c:?}");
    }

    #[test]
    fn helpers_do_the_same_kind_of_work() {
        let p = sample();
        let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(14));
        let mut q = p.clone();
        // look further along the plan too
        for m in candidates(&p, &goal) {
            apply(&mut q, &m);
        }
        q.schedule();
        for plan in [&p, &q] {
            for m in candidates(plan, &goal) {
                if let Move::Help { task, res, .. } = m {
                    assert!(same_group(plan, task, res), "{} helping on {}", plan.res_by_uid(res).unwrap().name, plan.tasks[plan.index_of_uid(task).unwrap()].name);
                }
            }
        }
    }

    #[test]
    fn as_close_as_a_sound_plan_gets() {
        // network and furniture finish about together, so both have to be shortened. The
        // furniture can't come sooner: the moving crew would be delivering it while packing.
        // Trying every set of up to four changes, the best is a day late.
        let p = sample();
        let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(7));
        let r = find(&p, &goal);
        assert!((r.fixes[0].late_days - 1.0).abs() < 0.01, "{}", text(&r, &p));
        let (delivery, order) = (uid(&p, "Furniture delivery"), uid(&p, "Order furniture"));
        assert!(!r.fixes.iter().any(|f| f.moves().contains(&Move::CutLag { owner: delivery, pred: order })), "{}", text(&r, &p));
        // each change is worth something in its option, and one way per link or task
        for f in &r.fixes {
            assert!(f.steps.iter().all(|s| s.gain_days > 0.0), "{}", text(&r, &p));
            for (k, s) in f.steps.iter().enumerate() {
                assert!(!f.steps[k + 1..].iter().any(|o| o.mv.same_target(&s.mv)), "{}", text(&r, &p));
            }
        }
        let singles: Vec<&Move> = r.fixes.iter().filter(|f| f.steps.len() == 1).map(|f| &f.steps[0].mv).collect();
        for (k, m) in singles.iter().enumerate() {
            assert!(!singles[k + 1..].iter().any(|o| o.same_target(m)), "{}", text(&r, &p));
        }
    }

    #[test]
    fn when_nothing_makes_it_the_closest_comes_first() {
        let p = sample();
        let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(14));
        let mut r = find(&p, &goal);
        add_odds(&p, &mut r, 100, |_| {});
        assert!(r.none_meets(), "{}", text(&r, &p));
        let closest = r.fixes.iter().map(|f| f.late_days).fold(f64::MAX, f64::min);
        assert!((r.fixes[0].late_days - closest).abs() < 0.5, "{}", text(&r, &p));
        assert!(text(&r, &p).contains("The closest is option A"));
    }

    #[test]
    fn a_freed_date_never_lands_in_the_past() {
        // "Review" waits for nothing but is pinned to finish no earlier than in three weeks.
        // Freeing it would move it to the start of the plan, a month ago: it can start today.
        let res = [("Ana", "Dev", 50.0, 1.0), ("Ben", "Dev", 50.0, 1.0)];
        let mut p = plan(&res, vec![
            (1, "Build", 25.0, vec![], vec![1], 80),
            (1, "Review", 3.0, vec![], vec![2], 0),
            (1, "Ship", 2.0, vec![(1, FS, 0.0), (2, FS, 0.0)], vec![2], 0),
        ]);
        let today = d("2027-01-04");
        let fnet = p.calendar().day_end(d("2027-01-25"));
        p.set_constraint(1, ConstraintType::Fnet, Some(fnet));
        p.schedule();
        let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(7)).as_of(today);
        let r = find(&p, &goal);
        let review = uid(&p, "Review");
        let best = r.fixes.first().expect("an option");
        assert!(best.steps.iter().any(|s| matches!(s.mv, Move::Unpin { task, from: Some(_) } if task == review)), "{}", text(&r, &p));
        assert!(best.plan.tasks[1].start.date() >= today, "{}", text(&r, &p));
        assert!(text(&r, &p).contains("start from today"));
        // without knowing today it frees the date outright
        let r0 = find(&p, &Goal { today: None, ..goal.clone() });
        assert!(r0.fixes.iter().any(|f| f.moves().contains(&Move::Unpin { task: review, from: None })), "{}", text(&r0, &p));
    }

    #[test]
    fn a_plan_with_work_left_in_the_past_says_so() {
        let p = sample();
        assert_eq!(count_overdue(&p, d("2026-11-01")), 0);
        let n = count_overdue(&p, d("2027-06-01"));
        assert!(n > 0);
        assert!(overdue_note(n).unwrap().contains("before today"));
        assert_eq!(cost_words(-240.0, "$"), "$240.00 less");
        assert_eq!(cost_words(0.2, "$"), "");
    }

    // ---- plans of other shapes ----

    type Row<'a> = (u32, &'a str, f64, Vec<(usize, LinkType, f64)>, Vec<u32>, u8);

    /// res: (name, group, rate, max units); rows: (level, name, days, preds by row (1-based), res uids, percent)
    fn plan(res: &[(&str, &str, f64, f64)], rows: Vec<Row>) -> Project {
        let mut p = Project::new_blank(d("2026-12-07"));
        for (n, g, rate, mu) in res {
            let u = p.alloc_res_uid();
            let mut r = Resource::new(u, n);
            r.group = g.to_string();
            r.rate = *rate;
            r.max_units = *mu;
            p.resources.push(r);
        }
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
        p.schedule();
        for (i, (_, _, _, _, _, pct)) in rows.iter().enumerate() {
            if *pct > 0 {
                p.set_percent(i, *pct);
            }
        }
        p.schedule();
        p
    }


    fn software(groups: bool) -> Project {
        let g = |s: &'static str| if groups { s } else { "" };
        let res = [
            ("Ana", g("Dev"), 60.0, 1.0),
            ("Ben", g("Dev"), 60.0, 1.0),
            ("Cleo", g("Dev"), 55.0, 1.0),
            ("Dina", g("QA"), 50.0, 1.0),
            ("Eli", g("QA"), 50.0, 0.5),
            ("Fay", g("Design"), 70.0, 1.0),
            ("SecCo", g("Vendors"), 120.0, 1.0),
        ];
        let mut p = plan(&res, vec![
            (1, "Design", 0.0, vec![], vec![], 0),
            (2, "UX research", 5.0, vec![], vec![6], 100),
            (2, "Mockups", 5.0, vec![(2, FS, 0.0)], vec![6], 40),
            (1, "Build", 0.0, vec![], vec![], 0),
            (2, "API", 10.0, vec![(3, FS, 0.0)], vec![1], 0),
            (2, "Web app", 12.0, vec![(3, FS, 0.0)], vec![2], 0),
            (2, "Integration", 4.0, vec![(5, FS, 0.0), (6, FS, 0.0)], vec![1, 2], 0),
            (1, "QA", 0.0, vec![], vec![], 0),
            (2, "Test plan", 3.0, vec![(3, FS, 0.0)], vec![4], 0),
            (2, "Testing", 8.0, vec![(7, FS, 0.0), (9, FS, 0.0)], vec![4], 0),
            (2, "Fix bugs", 5.0, vec![(10, SS, 3.0)], vec![2], 0),
            (2, "Security review", 5.0, vec![(7, FS, 5.0)], vec![7], 0),
            (1, "Launch", 0.0, vec![], vec![], 0),
            (2, "Release", 0.0, vec![(10, FS, 0.0), (11, FS, 0.0), (12, FS, 0.0)], vec![], 0),
        ]);
        let rel = p.tasks.len() - 1;
        p.tasks[rel].deadline = Some(p.tasks[rel].finish - Duration::days(9));
        p.schedule();
        p
    }

    fn construction() -> Project {
        let res = [
            ("Crew A", "Builders", 80.0, 1.0),
            ("Crew B", "Builders", 80.0, 1.0),
            ("Sparky", "Electrical", 90.0, 1.0),
            ("Pipes", "Plumbing", 90.0, 1.0),
            ("Inspector", "Council", 0.0, 1.0),
        ];
        let mut p = plan(&res, vec![
            (1, "Structure", 0.0, vec![], vec![], 0),
            (2, "Foundation", 5.0, vec![], vec![1], 0),
            (2, "Concrete cure", 7.0, vec![(2, FS, 0.0)], vec![], 0),
            (2, "Framing", 10.0, vec![(3, FS, 0.0)], vec![1], 0),
            (2, "Roof", 5.0, vec![(4, FS, 0.0)], vec![2], 0),
            (1, "Services", 0.0, vec![], vec![], 0),
            (2, "Electrical rough-in", 6.0, vec![(4, FS, 0.0)], vec![3], 0),
            (2, "Plumbing rough-in", 5.0, vec![(4, FS, 0.0)], vec![4], 0),
            (2, "Inspection", 1.0, vec![(7, FS, 0.0), (8, FS, 2.0)], vec![5], 0),
            (2, "Drywall", 8.0, vec![(9, FS, 0.0), (5, FS, 0.0)], vec![2], 0),
            (2, "Paint", 4.0, vec![(10, FS, 2.0)], vec![1], 0),
            (2, "Handover", 0.0, vec![(11, FS, 0.0)], vec![], 0),
        ]);
        p.tasks[2].task_type = TaskType::FixedDuration;
        // inspector booked: no earlier than a date a bit after it would otherwise be
        let insp = 8;
        let c = p.tasks[insp].start + Duration::days(3);
        p.set_constraint(insp, ConstraintType::Snet, Some(c));
        p.tasks[0].deadline = Some(p.tasks[0].finish - Duration::days(5));
        p.schedule();
        p
    }

    #[test]
    fn waits_are_not_overlapped() {
        // concrete curing: fixed length, nobody on it
        let p = construction();
        let cure = p.index_of_uid(uid(&p, "Concrete cure")).unwrap();
        for g in [default_goal(&p), Goal::project_by(&p, p.finish_date().date() - Duration::days(10))] {
            let r = find(&p, &g);
            assert!(!r.fixes.is_empty());
            for f in &r.fixes {
                for s in &f.steps {
                    if let Move::Overlap { owner, pred, .. } = s.mv {
                        assert!(owner != p.tasks[cure].uid && pred != p.tasks[cure].uid, "{}", text(&r, &p));
                    }
                }
            }
        }
    }

    #[test]
    fn starting_early_doesnt_give_the_same_person_two_tasks_at_once() {
        // Ben builds the web app and is on integration too: overlapping them gains nothing real
        let p = software(true);
        let r = find(&p, &default_goal(&p));
        let (integ, web) = (uid(&p, "Integration"), uid(&p, "Web app"));
        for f in &r.fixes {
            assert!(!f.moves().iter().any(|m| matches!(m, Move::Overlap { owner, pred, .. } if *owner == integ && *pred == web)), "{}", text(&r, &p));
        }
        assert!(r.fixes[0].meets(), "{}", text(&r, &p));
        // a start-to-start wait says so
        let fix_bugs = uid(&p, "Fix bugs");
        let testing = uid(&p, "Testing");
        let mut q = p.clone();
        apply(&mut q, &Move::CutLag { owner: fix_bugs, pred: testing });
        q.schedule();
        let (what, _) = describe(&p, &q, &Move::CutLag { owner: fix_bugs, pred: testing });
        assert_eq!(what, "Start \"Fix bugs\" when \"Testing\" starts, instead of 3 days after");
    }

    #[test]
    fn the_assistant_hears_what_was_held_back() {
        let p = software(true);
        let r = find(&p, &default_goal(&p).as_of(d("2026-12-07")));
        let b = brief(&r, &p);
        assert!(b.starts_with(&text(&r, &p)), "{b}");
        assert!(!r.held.is_empty() && r.held.windows(2).all(|w| w[0].gain_days >= w[1].gain_days), "{b}");
        assert!(b.contains("The changes PlanDeck held back, one by one:\n- "), "{b}");
        assert!(b.contains("two things to do at once (\""), "{b}");
    }

    #[test]
    fn three_chains_that_finish_together() {
        let res = [("A", "G", 10.0, 1.0), ("B", "G", 10.0, 1.0), ("C", "G", 10.0, 1.0), ("D", "G", 10.0, 1.0), ("E", "G", 10.0, 1.0), ("F", "G", 10.0, 1.0)];
        let p = plan(&res, vec![
            (1, "A1", 5.0, vec![], vec![1], 0),
            (1, "A2", 5.0, vec![(1, FS, 0.0)], vec![2], 0),
            (1, "B1", 5.0, vec![], vec![3], 0),
            (1, "B2", 5.0, vec![(3, FS, 0.0)], vec![4], 0),
            (1, "C1", 5.0, vec![], vec![5], 0),
            (1, "C2", 5.0, vec![(5, FS, 0.0)], vec![6], 0),
            (1, "Done", 0.0, vec![(2, FS, 0.0), (4, FS, 0.0), (6, FS, 0.0)], vec![], 0),
        ]);
        // no one change brings the finish in: all three chains have to start their second
        // task early
        let r = find(&p, &Goal::project_by(&p, p.finish_date().date() - Duration::days(2)));
        assert!(r.fixes.first().is_some_and(|f| f.meets() && f.steps.len() == 3), "{}", text(&r, &p));
    }

    /// Small, seeded random numbers.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            z ^ (z >> 31)
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
        fn chance(&mut self, pct: u64) -> bool {
            self.below(100) < pct
        }
    }

    /// A random plan: phases of tasks, links back to earlier tasks, people in groups, some
    /// waits, pinned dates, deadlines, progress and fixed-duration waits with nobody on them.
    fn random_plan(rng: &mut Rng, n: usize) -> Project {
        let mut p = Project::new_blank(d("2026-11-02"));
        let groups = ["Dev", "QA", "Ops", ""];
        let nres = 2 + rng.below(6) as usize;
        for k in 0..nres {
            let u = p.alloc_res_uid();
            let mut r = Resource::new(u, &format!("P{k}"));
            let ng = if rng.chance(20) { 4 } else { 3 };
            r.group = groups[rng.below(ng) as usize].to_string();
            r.rate = 40.0 + rng.below(60) as f64;
            r.max_units = if rng.chance(15) { 0.5 } else { 1.0 };
            p.resources.push(r);
        }
        let mut level = 1;
        for k in 0..n {
            let uid = p.alloc_uid();
            // a phase now and then
            let summary = k + 1 < n && rng.chance(12);
            if summary {
                level = 1;
            }
            let days = if summary { 0 } else if rng.chance(8) { 0 } else { 1 + rng.below(10) as i64 };
            let mut t = Task::new(uid, &format!("T{k}"), days * DAY_MIN);
            t.level = level;
            if summary {
                level = 2;
            } else if days > 0 && !rng.chance(10) {
                let a = 1 + rng.below(nres as u64) as u32;
                t.assignments.push(Assignment::new(a, 1.0, days * DAY_MIN));
                if rng.chance(20) {
                    let b = 1 + rng.below(nres as u64) as u32;
                    if b != a {
                        t.assignments.push(Assignment::new(b, 1.0, days * DAY_MIN));
                    }
                }
            } else if days > 0 && rng.chance(50) {
                t.task_type = TaskType::FixedDuration;
            }
            p.tasks.push(t);
        }
        let uids: Vec<u32> = p.tasks.iter().map(|t| t.uid).collect();
        for k in 1..n {
            let extra = if rng.chance(25) { 3 } else { 1 };
            let links = if rng.chance(15) { 0 } else { 1 + rng.below(extra) };
            for _ in 0..links {
                let j = k - 1 - rng.below(k.min(6) as u64) as usize;
                if p.tasks[k].preds.iter().any(|l| l.pred == uids[j]) {
                    continue;
                }
                let kind = match rng.below(10) {
                    0 => LinkType::SS,
                    1 => LinkType::FF,
                    _ => LinkType::FS,
                };
                let lag = match rng.below(10) {
                    0 | 1 => (1 + rng.below(5) as i64) * DAY_MIN,
                    2 => -(DAY_MIN),
                    _ => 0,
                };
                p.tasks[k].preds.push(Link { pred: uids[j], kind, lag });
            }
        }
        p.schedule();
        for k in 0..n {
            if p.tasks[k].summary {
                continue;
            }
            if rng.chance(8) {
                let c = p.tasks[k].start + Duration::days(rng.below(6) as i64);
                p.set_constraint(k, ConstraintType::Snet, Some(c));
            }
            if rng.chance(6) {
                p.tasks[k].deadline = Some(p.tasks[k].finish + Duration::days(rng.below(10) as i64 - 6));
            }
            if k < n / 5 && rng.chance(60) && p.tasks[k].duration > 0 {
                p.set_percent(k, [100, 50, 20][rng.below(3) as usize]);
            }
            if rng.chance(3) {
                p.tasks[k].mode = TaskMode::Manual;
                p.tasks[k].manual_start = Some(p.tasks[k].start);
            }
        }
        p.schedule();
        p
    }

    /// Everything an option says must hold.
    fn check(base: &Project, r: &Rescue, label: &str) -> Vec<String> {
        let goal = &r.goal;
        let mut bad = vec![];
        let people = base.tasks.iter().any(|t| !t.summary && work_units_of(base, t) > 0.0);
        for (k, f) in r.fixes.iter().enumerate() {
            let tag = format!("{label} option {}", (b'A' + k as u8) as char);
            let mut q = base.clone();
            let n = apply_all(&mut q, &f.moves());
            q.schedule();
            if n != f.steps.len() {
                bad.push(format!("{tag}: only {n} of {} changes apply", f.steps.len()));
            }
            if goal.finish_in(&q) != f.finish {
                bad.push(format!("{tag}: applying gives {} not {}", goal.finish_in(&q), f.finish));
            }
            if (goal.late_days(&q) - f.late_days).abs() > 0.01 {
                bad.push(format!("{tag}: late {} vs {}", goal.late_days(&q), f.late_days));
            }
            if !keeps_plan_sound(base, &q, goal) {
                bad.push(format!("{tag}: not sound (cycle, missed deadline or double booking)"));
            }
            if f.gain_days <= 0.0 {
                bad.push(format!("{tag}: gains {}", f.gain_days));
            }
            for (i, st) in f.steps.iter().enumerate() {
                if st.gain_days <= 0.0 && st.needed.is_empty() {
                    bad.push(format!("{tag}: step worth {} and not needed: {}", st.gain_days, st.what));
                }
                if f.steps[i + 1..].iter().any(|o| o.mv.same_target(&st.mv)) {
                    bad.push(format!("{tag}: same link or task changed twice"));
                }
                match &st.mv {
                    Move::Overlap { owner, pred, .. } => {
                        let oi = base.index_of_uid(*owner).unwrap();
                        let pi = base.index_of_uid(*pred).unwrap();
                        let l = base.tasks[oi].preds.iter().find(|l| l.pred == *pred).unwrap();
                        if l.lag > 0 {
                            bad.push(format!("{tag}: overlap across a wait: {}", st.what));
                        }
                        if is_wait(base, oi, people) || is_wait(base, pi, people) {
                            bad.push(format!("{tag}: overlap with a wait task: {}", st.what));
                        }
                    }
                    Move::Help { task, res, .. } => {
                        let i = base.index_of_uid(*task).unwrap();
                        let r = base.res_by_uid(*res).unwrap();
                        let known = base.tasks[i].assignments.iter().filter_map(|a| base.res_by_uid(a.res)).any(|o| !o.group.is_empty());
                        if known && !same_group(base, *task, *res) {
                            bad.push(format!("{tag}: {} from another group: {}", r.name, st.what));
                        }
                    }
                    _ => {}
                }
            }
            if r.fixes[..k].iter().any(|o| same_moves(&o.moves(), &f.moves())) {
                bad.push(format!("{tag}: same as an earlier option"));
            }
        }
        if r.none_meets() && !r.fixes.is_empty() {
            let closest = r.fixes.iter().map(|f| f.late_days).fold(f64::MAX, f64::min);
            if r.fixes[0].late_days > closest + 0.5 && r.fixes[0].odds.unwrap_or(0.0) < 0.05 {
                bad.push(format!("{label}: option A {} late, closest {closest}", r.fixes[0].late_days));
            }
        }
        bad
    }

    #[test]
    fn random_plans_hold_up() {
        let mut rng = Rng(7);
        let mut problems = vec![];
        for seed in 0..60u64 {
            let n = 4 + rng.below(30) as usize;
            let p = random_plan(&mut rng, n);
            let today = p.tasks[0].start.date() + Duration::days(rng.below(30) as i64);
            let goals = [default_goal(&p), Goal::project_by(&p, p.finish_date().date() - Duration::days(1 + rng.below(20) as i64)).as_of(today)];
            for (gk, g) in goals.iter().enumerate() {
                let r = find(&p, g);
                let b = check(&p, &r, &format!("seed {seed} goal {gk}"));
                if !b.is_empty() {
                    problems.push(format!("{}\n{}", b.join("\n"), text(&r, &p)));
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n----\n"));
    }
}
