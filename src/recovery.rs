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
use chrono::NaiveDateTime;
use std::collections::HashSet;

/// What has to be done by when: a task (summary or not), or the whole project.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    pub task: Option<u32>,
    pub by: NaiveDateTime,
}

impl Goal {
    /// The whole project by the end of `day`.
    pub fn project_by(p: &Project, day: chrono::NaiveDate) -> Goal {
        Goal { task: None, by: p.calendar().day_end(day) }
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
        return Goal { task: Some(t.uid), by: t.deadline.unwrap_or(t.finish) };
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
    /// Make the task "as soon as possible" again.
    Unpin { task: u32 },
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
            Move::Unpin { task } => (*task, 0, false),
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
        Move::Unpin { task } => {
            let Some(i) = p.index_of_uid(*task) else { return false };
            p.set_constraint(i, ConstraintType::Asap, None);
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

/// Units of the work resources on task `i`.
fn work_units(p: &Project, i: usize) -> f64 {
    p.tasks[i]
        .assignments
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
    /// Working days it brings the goal in by, after the steps before it.
    pub gain_days: f64,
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
}

impl Rescue {
    pub fn on_track(&self) -> bool {
        self.late_days <= 0.0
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
        if l.kind == LinkType::FS && !pred.summary && !pred.is_milestone() && pred.percent < 100 && pred.duration >= mpd {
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
                out.push(Move::Unpin { task: t.uid });
            }
        }
        if t.task_type != TaskType::FixedDuration && t.duration - t.actual_duration() >= mpd && work_units(p, i) > 0.0 {
            for r in &work_res {
                if !t.has_resource(r.uid) {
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

/// Try a change on `base` (scheduled). None when it doesn't help, makes a loop, makes
/// someone do two things at once or makes another deadline missed.
fn try_move(base: &Project, goal: &Goal, m: &Move) -> Option<Tried> {
    let mut q = base.clone();
    if !apply(&mut q, m) {
        return None;
    }
    q.schedule();
    if q.cycle_warning && !base.cycle_warning {
        return None;
    }
    let gain = work_days(base, goal.finish_in(&q), goal.finish_in(base));
    if gain < 0.01 {
        return None;
    }
    if let Move::Help { task, res, .. } = m {
        let i = q.index_of_uid(*task)?;
        let (s, f) = (q.tasks[i].start, q.tasks[i].finish);
        let busy = q.tasks.iter().enumerate().any(|(j, o)| {
            j != i && !o.summary && o.percent < 100 && o.has_resource(*res) && o.start < f && o.finish > s
        });
        if busy {
            return None;
        }
    }
    let newly_missed = q.tasks.iter().zip(&base.tasks).any(|(a, b)| {
        Some(a.uid) != goal.task && a.deadline_missed() && !b.deadline_missed()
    });
    if newly_missed {
        return None;
    }
    Some(Tried { mv: m.clone(), plan: q, gain })
}

/// Working days of buffer worth aiming for beyond the date, so an option isn't on time only
/// if nothing else slips.
const BUFFER_DAYS: f64 = 2.0;

/// Working days the goal is done before its date (negative when late).
fn spare(p: &Project, goal: &Goal) -> f64 {
    work_days(p, goal.finish_in(p), goal.by)
}

fn score(t: &Tried, need: f64, p: &Project) -> f64 {
    t.gain.min(need) - 0.25 * t.mv.risk(p)
}

/// The changes `base` needs to meet the goal, picked one at a time; then the ones the result
/// doesn't need are left out again.
fn greedy(base: &Project, goal: &Goal, allow: &dyn Fn(&Move) -> bool, tried: &mut usize) -> Vec<Move> {
    let mut cur = base.clone();
    let mut picked: Vec<Move> = vec![];
    for _ in 0..6 {
        // what's still needed to meet the date with some buffer
        let need = BUFFER_DAYS - spare(&cur, goal);
        if need <= 0.0 {
            break;
        }
        let best = candidates(&cur, goal)
            .into_iter()
            .filter(|m| allow(m) && !picked.iter().any(|x| x.same_target(m)))
            .filter_map(|m| {
                *tried += 1;
                try_move(&cur, goal, &m)
            })
            .max_by(|a, b| score(a, need, &cur).total_cmp(&score(b, need, &cur)));
        let Some(best) = best else { break };
        picked.push(best.mv);
        cur = best.plan;
    }
    // leave out what the result doesn't need: changes without which it's as safe
    let want = spare(&cur, goal).min(BUFFER_DAYS);
    if want >= 0.0 && picked.len() > 1 {
        let mut k = picked.len();
        while k > 0 {
            k -= 1;
            let mut without = picked.clone();
            without.remove(k);
            let q = with_moves(base, &without);
            if spare(&q, goal) >= want - 0.01 {
                picked = without;
            }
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
            let lag = before
                .index_of_uid(*owner)
                .and_then(|i| before.tasks[i].preds.iter().find(|l| l.pred == *pred))
                .map(|l| before.fmt_lag(l.lag).trim_start_matches('+').to_string())
                .unwrap_or_default();
            (
                format!("Drop the wait of {lag} between \"{}\" and \"{}\"", name(*pred), name(*owner)),
                "Only if nothing really has to happen in that time, such as a delivery, drying or an approval.".into(),
            )
        }
        Move::Unpin { task } => {
            let (kind, date) = before
                .index_of_uid(*task)
                .map(|i| {
                    let t = &before.tasks[i];
                    (t.constraint_kind().label().to_lowercase(), t.constraint.map(|c| c.format("%a %-d %b").to_string()).unwrap_or_default())
                })
                .unwrap_or_default();
            (
                format!("Let \"{}\" start as soon as it can (it's set to \"{kind}\" {date})", name(*task)),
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
                format!("{who} is free then. ")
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
    let mut cur = base.clone();
    let mut steps = vec![];
    for m in moves {
        let mut next = cur.clone();
        apply(&mut next, m);
        next.schedule();
        let (what, watch) = describe(&cur, &next, m);
        let gain_days = work_days(&cur, goal.finish_in(&next), goal.finish_in(&cur));
        steps.push(Step { mv: m.clone(), what, watch, gain_days });
        cur = next;
    }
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
    };
    if late <= 0.0 {
        return out;
    }
    let mut tried = 0;
    let mut lists: Vec<(String, Vec<Move>)> = vec![];
    let all = greedy(&base, goal, &|_| true, &mut tried);
    lists.push(("Recommended".into(), all.clone()));
    if all.iter().any(|m| m.is_help()) {
        lists.push(("Without adding people".into(), greedy(&base, goal, &|m| !m.is_help(), &mut tried)));
    }
    if all.iter().any(|m| m.is_overlap()) {
        lists.push(("Without overlapping tasks".into(), greedy(&base, goal, &|m| !m.is_overlap(), &mut tried)));
    }
    // single changes that help most on their own
    let need = late + BUFFER_DAYS;
    let mut singles: Vec<Tried> = candidates(&base, goal)
        .iter()
        .filter_map(|m| {
            tried += 1;
            try_move(&base, goal, m)
        })
        .collect();
    singles.sort_by(|a, b| score(b, need, &base).total_cmp(&score(a, need, &base)));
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
pub fn text(r: &Rescue, p: &Project) -> String {
    let d = |x: NaiveDateTime| x.format("%a %-d %b %Y").to_string();
    let mut s = String::new();
    let odds = |o: Option<f64>| o.map(|c| format!(" ({})", forecast::odds_words(c))).unwrap_or_default();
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
        return s;
    }
    for (k, f) in r.fixes.iter().enumerate() {
        let letter = (b'A' + k as u8) as char;
        let result = if f.meets() {
            "on time".to_string()
        } else {
            format!("still {} late", days_words(f.late_days))
        };
        let cost = if f.extra_cost.abs() >= 0.5 { format!(", {} extra", money(f.extra_cost, &p.currency)) } else { String::new() };
        let title = if f.title.is_empty() { String::new() } else { format!("{}: ", f.title) };
        s.push_str(&format!("\n{letter}. {title}done {} ({result}){}{cost}\n", d(f.finish), odds(f.odds)));
        for st in &f.steps {
            s.push_str(&format!("   - {} ({} sooner)\n     {}\n", st.what, days_words(st.gain_days), st.watch));
        }
    }
    s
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
        assert!(c.contains(&Move::Unpin { task: test }), "{c:?}");
        // the wait isn't driving while the pinned date is; after unpinning it is
        let mut q = p.clone();
        apply(&mut q, &Move::Unpin { task: test });
        q.schedule();
        let c2 = candidates(&q, &goal);
        assert!(c2.contains(&Move::CutLag { owner: p.tasks[1].uid, pred: p.tasks[0].uid }), "{c2:?}");
    }

    #[test]
    fn the_default_goal_is_a_missed_deadline_or_else_the_baseline() {
        // the sample has slipped past its baseline but still meets its deadline
        let mut p = Project::sample(d("2026-03-16"));
        let g = default_goal(&p);
        assert_eq!(g.task, None);
        let bf = p.tasks.iter().filter_map(|t| t.baseline.map(|b| b.1)).max().unwrap();
        assert_eq!(g.by.date(), bf.date());
        let r = find(&p, &g);
        assert!(r.fixes.iter().any(|f| f.meets()), "{}", text(&r, &p));
        // with a deadline it misses, that comes first
        let last = p.tasks.len() - 1;
        p.tasks[last].deadline = Some(p.tasks[last].finish - Duration::days(3));
        p.schedule();
        let g = default_goal(&p);
        assert_eq!(g.task, Some(p.tasks[last].uid));
    }
}
