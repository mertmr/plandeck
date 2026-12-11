//! "Get back on track": ways to make a late plan meet a date.
//! Walks back along links driving the goal and tries edits Microsoft Project supports.

use crate::{diff::work_days, forecast::{self, Spread}, model::*};
use chrono::{NaiveDate, NaiveDateTime};
use std::collections::HashSet;

const BUFFER_DAYS: f64 = 2.0; const MIN_GAIN_DAYS: f64 = 1.0; const MAX_STEPS: usize = 6;
const SEARCH_WORK: usize = 700_000_000; const MIN_TRIES: usize = 40;
pub const ODDS_RUNS: usize = 600;

#[derive(Clone, Debug, PartialEq)]
pub struct Goal { pub task: Option<u32>, pub by: NaiveDateTime, pub today: Option<NaiveDate> }
impl Goal {
    pub fn project_by(p: &Project, day: NaiveDate) -> Goal { Goal { task: None, by: p.calendar().day_end(day), today: None } }
    pub fn task_by(uid: u32, by: NaiveDateTime) -> Goal { Goal { task: Some(uid), by, today: None } }
    pub fn as_of(mut self, today: NaiveDate) -> Goal { self.today = Some(today); self }
    pub fn finish_in(&self, p: &Project) -> NaiveDateTime { self.task.and_then(|u| p.index_of_uid(u)).map_or_else(|| p.finish_date(), |i| p.tasks[i].finish) }
    pub fn late_days(&self, p: &Project) -> f64 { work_days(p, self.by, self.finish_in(p)).max(0.0) }
    pub fn what(&self, p: &Project) -> String { self.task.and_then(|u| p.index_of_uid(u)).map_or_else(|| "the project".into(), |i| format!("\"{}\"", p.tasks[i].name)) }
}

pub fn default_goal(p: &Project) -> Goal {
    if let Some(t) = p.tasks.iter().filter(|t| t.percent < 100 && t.deadline_missed()).min_by_key(|t| t.deadline) { return Goal::task_by(t.uid, t.deadline.unwrap_or(t.finish)); }
    let finish = p.finish_date();
    if let Some(bf) = p.tasks.iter().filter_map(|t| t.baseline.map(|b| b.1)).max().filter(|&bf| work_days(p, bf, finish) >= 0.5) { return Goal::project_by(p, bf.date()); }
    Goal::project_by(p, p.calendar().sub(finish, 5 * p.minutes_per_day.max(1)).date())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Move {
    Overlap { owner: u32, pred: u32, lag: i64, share: u8 },
    CutLag { owner: u32, pred: u32 },
    Unpin { task: u32, from: Option<NaiveDateTime> },
    Help { task: u32, res: u32, units: f64 },
}
impl Move {
    fn risk(&self, p: &Project) -> f64 {
        match self {
            Move::CutLag { .. } => 0.2, Move::Unpin { .. } => 0.4,
            Move::Overlap { share, .. } => if *share >= 75 { 0.5 } else { 1.0 },
            Move::Help { task, res, .. } => if same_group(p, *task, *res) { 0.5 } else { 0.8 },
        }
    }
    fn same_target(&self, o: &Move) -> bool {
        match (self, o) {
            (Move::Overlap { owner: a, pred: b, .. } | Move::CutLag { owner: a, pred: b }, Move::Overlap { owner: c, pred: d, .. } | Move::CutLag { owner: c, pred: d }) => (a, b) == (c, d),
            (Move::Unpin { task: a, .. }, Move::Unpin { task: b, .. }) | (Move::Help { task: a, .. }, Move::Help { task: b, .. }) => a == b,
            _ => false,
        }
    }
    pub fn is_help(&self) -> bool { matches!(self, Move::Help { .. }) }
    pub fn is_overlap(&self) -> bool { matches!(self, Move::Overlap { .. }) }
}

fn same_group(p: &Project, task: u32, res: u32) -> bool {
    let (Some(r), Some(i)) = (p.res_by_uid(res), p.index_of_uid(task)) else { return false };
    !r.group.is_empty() && p.tasks[i].assignments.iter().filter_map(|a| p.res_by_uid(a.res)).any(|o| o.group == r.group)
}

pub fn apply(p: &mut Project, m: &Move) -> bool {
    match m {
        Move::Overlap { owner, pred, .. } | Move::CutLag { owner, pred } => {
            let lag = match m { Move::Overlap { lag, .. } => *lag, _ => 0 };
            p.index_of_uid(*owner).and_then(|i| p.tasks[i].preds.iter_mut().find(|l| l.pred == *pred)).is_some_and(|l| { l.lag = lag; true })
        }
        Move::Unpin { task, from } => {
            let Some(i) = p.index_of_uid(*task) else { return false };
            p.set_constraint(i, if from.is_some() { ConstraintType::Snet } else { ConstraintType::Asap }, *from); true
        }
        Move::Help { task, res, units } => {
            let Some(i) = p.index_of_uid(*task) else { return false };
            let wu = work_units(p, &p.tasks[i]);
            if p.tasks[i].has_resource(*res) || wu <= 0.0 || *units <= 0.0 { return false; }
            let (done, kind, half) = (p.tasks[i].actual_duration(), p.tasks[i].task_type, (p.minutes_per_day.max(2) / 2) as f64);
            let nd = done + (((p.tasks[i].duration - done) as f64 * wu / (wu + units) / half).ceil() * half) as i64;
            p.tasks[i].assignments.push(Assignment::new(*res, *units, 0));
            p.tasks[i].task_type = TaskType::FixedUnits; p.set_duration(i, nd); p.tasks[i].task_type = kind; true
        }
    }
}

fn work_units(p: &Project, t: &Task) -> f64 { t.assignments.iter().filter(|a| p.res_by_uid(a.res).is_some_and(|r| r.kind == ResKind::Work)).map(|a| a.units).sum() }
fn is_wait(p: &Project, i: usize, people: bool) -> bool { work_units(p, &p.tasks[i]) <= 0.0 && (people || p.tasks[i].task_type == TaskType::FixedDuration) }

#[derive(Clone, Debug)]
pub struct Step { pub mv: Move, pub what: String, pub watch: String, pub gain_days: f64, pub needed: String }
impl Step {
    pub fn worth(&self) -> String {
        if self.gain_days < 0.01 && !self.needed.is_empty() { format!("needed with the others: without it, they would {}", self.needed) } else { format!("worth {}", days_words(self.gain_days)) }
    }
}
#[derive(Clone, Debug)]
pub struct Fix {
    pub title: String, pub steps: Vec<Step>, pub plan: Project, pub finish: NaiveDateTime,
    pub late_days: f64, pub gain_days: f64, pub extra_cost: f64, pub odds: Option<f64>,
}
impl Fix {
    pub fn meets(&self) -> bool { self.late_days <= 0.0 }
    pub fn moves(&self) -> Vec<Move> { self.steps.iter().map(|s| s.mv.clone()).collect() }
}
#[derive(Clone, Debug)]
pub struct Rescue {
    pub goal: Goal, pub goal_name: String, pub finish: NaiveDateTime, pub late_days: f64,
    pub odds: Option<f64>, pub fixes: Vec<Fix>, pub tried: usize, pub cut_short: bool,
    pub overdue: usize, pub held_back: Vec<(Clash, usize)>, pub held: Vec<Held>,
}
impl Rescue {
    pub fn on_track(&self) -> bool { self.late_days <= 0.0 }
    pub fn none_meets(&self) -> bool { !self.on_track() && !self.fixes.iter().any(Fix::meets) }
}
#[derive(Clone, Debug)]
pub struct Held { pub what: String, pub gain_days: f64, pub clash: Clash }
#[derive(Clone, Debug, PartialEq)]
pub struct Clash { pub why: String, pub which: String }
impl Clash {
    fn new(why: String) -> Clash { Clash { why, which: String::new() } }
    pub fn words(&self) -> String { if self.which.is_empty() { self.why.clone() } else { format!("{} ({})", self.why, self.which) } }
}

pub fn count_overdue(p: &Project, today: NaiveDate) -> usize {
    p.tasks.iter().filter(|t| !t.summary && t.percent < 100 && t.finish.date() < today).count()
}
pub fn overdue_note(n: usize) -> Option<String> {
    let w = match n { 0 => return None, 1 => "1 unfinished task".into(), _ => format!("{n} unfinished tasks") };
    Some(format!("{w} should have finished before today, so these dates are sooner than the work can really be done. Update their progress and dates first."))
}
pub fn held_back_note(r: &Rescue) -> Option<String> {
    let total: usize = r.held_back.iter().map(|h| h.1).sum();
    if total == 0 { return None; }
    let mut why: Vec<String> = r.held_back.iter().take(3).map(|(c, n)| match (r.held_back.len() > 1, c.which.is_empty()) {
        (true, true) => format!("{} ({n})", c.why), (true, false) => format!("{} ({n}, such as {})", c.why, c.which),
        (false, true) => c.why.clone(), (false, false) => format!("{} (such as {})", c.why, c.which),
    }).collect();
    if r.held_back.len() > 3 { why.push("other reasons".into()); }
    let list = if why.len() == 1 { why[0].clone() } else { format!("{} or {}", why[..why.len() - 1].join(", "), why[why.len() - 1]) };
    let ch = if total == 1 { "1 change that would bring it in sooner, because it".into() } else { format!("{total} changes that would bring it in sooner, because they") };
    Some(format!("Held back {ch} would {list}."))
}
pub fn cost_words(c: f64, currency: &str) -> String {
    if c >= 0.5 { format!("{} extra", money(c, currency)) } else if c <= -0.5 { format!("{} less", money(-c, currency)) } else { String::new() }
}

/// Tasks and binding links that decide when the goal finishes.
fn driving(p: &Project, goal: &Goal) -> (Vec<usize>, Vec<(usize, usize)>) {
    let parents = p.parents();
    let leaves_at = |i: usize, fin: bool| -> Vec<usize> {
        (i + 1..p.subtree_end(i)).filter(|&j| !p.tasks[j].summary && if fin { p.tasks[j].finish == p.tasks[i].finish } else { p.tasks[j].start == p.tasks[i].start }).collect()
    };
    let mut todo: Vec<usize> = match goal.task.and_then(|u| p.index_of_uid(u)) {
        Some(i) if p.tasks[i].summary => leaves_at(i, true),
        Some(i) => vec![i],
        None => { let f = p.finish_date(); (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary && p.tasks[i].finish == f).collect() }
    };
    let (mut seen, mut seen_links, mut tasks, mut links) = (HashSet::new(), HashSet::new(), vec![], vec![]);
    while let Some(i) = todo.pop() {
        if !seen.insert(i) || p.tasks[i].percent >= 100 { continue; }
        tasks.push(i);
        let t = &p.tasks[i];
        if t.actual_start.is_some() || t.mode == TaskMode::Manual { continue; }
        let (cal, mut cur) = (p.task_calendar(t), Some(i));
        while let Some(ci) = cur {
            for (k, l) in p.tasks[ci].preds.iter().enumerate() {
                let Some(pi) = p.index_of_uid(l.pred) else { continue };
                let pt = &p.tasks[pi];
                let fin = matches!(l.kind, LinkType::FS | LinkType::FF);
                let anchor = if fin { pt.finish } else { pt.start };
                let at = if matches!(l.kind, LinkType::FS | LinkType::SS) { t.start } else { t.finish };
                if cal.work_between(cal.add(anchor, l.lag), at).abs() > 1 { continue; }
                if seen_links.insert((ci, k)) { links.push((ci, k)); }
                if pt.summary { todo.extend(leaves_at(pi, fin)); } else { todo.push(pi); }
            }
            cur = parents[ci];
        }
    }
    (tasks, links)
}

fn candidates(p: &Project, goal: &Goal) -> Vec<Move> {
    let ((tasks, links), mpd) = (driving(p, goal), p.minutes_per_day.max(1));
    let people = p.tasks.iter().any(|t| !t.summary && work_units(p, t) > 0.0);
    let mut out = vec![];
    for (oi, k) in links {
        let owner = &p.tasks[oi];
        if owner.percent > 0 || owner.actual_start.is_some() { continue; }
        let l = &owner.preds[k];
        let Some(pi) = p.index_of_uid(l.pred) else { continue };
        let pred = &p.tasks[pi];
        if l.lag > 0 { out.push(Move::CutLag { owner: owner.uid, pred: pred.uid }); }
        if l.kind == LinkType::FS && l.lag <= 0 && !pred.summary && !pred.is_milestone()
            && pred.percent < 100 && pred.duration >= mpd && !is_wait(p, oi, people) && !is_wait(p, pi, people)
        {
            for share in [75u8, 50] {
                let lead = (pred.duration * (100 - share as i64) / 100 + 30) / 60 * 60;
                if lead > 0 && -lead < l.lag { out.push(Move::Overlap { owner: owner.uid, pred: pred.uid, lag: -lead, share }); }
            }
        }
    }
    let work_res: Vec<&Resource> = p.resources.iter().filter(|r| r.kind == ResKind::Work && r.max_units > 0.0).collect();
    for &i in &tasks {
        let t = &p.tasks[i];
        if t.summary || t.is_milestone() || t.mode == TaskMode::Manual { continue; }
        if let Some(c) = t.constraint.filter(|_| t.actual_start.is_none()) {
            let cal = p.task_calendar(t);
            let binds = match t.constraint_kind() {
                ConstraintType::Snet | ConstraintType::Mso => cal.work_between(c, t.start).abs() <= 1 || t.start <= c,
                ConstraintType::Fnet | ConstraintType::Mfo => cal.work_between(c, t.finish).abs() <= 1 || t.finish <= c,
                _ => false,
            };
            if binds { out.push(Move::Unpin { task: t.uid, from: goal.today.map(|d| cal.day_start(d)).filter(|&d| d < c) }); }
        }
        if t.task_type != TaskType::FixedDuration && t.duration - t.actual_duration() >= mpd && work_units(p, t) > 0.0 {
            let groups: HashSet<&str> = t.assignments.iter().filter_map(|a| p.res_by_uid(a.res))
                .filter(|r| !r.group.is_empty()).map(|r| r.group.as_str()).collect();
            for r in &work_res {
                if !t.has_resource(r.uid) && (groups.is_empty() || groups.contains(r.group.as_str())) {
                    out.push(Move::Help { task: t.uid, res: r.uid, units: r.max_units.min(1.0) });
                }
            }
        }
    }
    out
}

struct Tried { mv: Move, plan: Project, gain: f64 }

fn feeding(p: &Project, goal: &Goal) -> Vec<usize> {
    let leaves = |i: usize| if p.tasks[i].summary { (i + 1..p.subtree_end(i)).filter(|&j| !p.tasks[j].summary).collect() } else { vec![i] };
    let mut todo = match goal.task.and_then(|u| p.index_of_uid(u)) {
        Some(i) => leaves(i), None => (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).collect(),
    };
    let (parents, mut seen) = (p.parents(), HashSet::new());
    while let Some(i) = todo.pop() {
        if !seen.insert(i) { continue; }
        let mut j = Some(i);
        while let Some(k) = j {
            for l in &p.tasks[k].preds { if let Some(pi) = p.index_of_uid(l.pred) { todo.extend(leaves(pi)); } }
            j = parents[k];
        }
    }
    let mut out: Vec<usize> = seen.into_iter().filter(|&i| p.tasks[i].percent < 100).collect();
    out.sort_unstable();
    out
}

fn pressure(p: &Project, goal: &Goal, feed: &[usize]) -> f64 {
    feed.iter().map(|&i| work_days(p, goal.by, p.tasks[i].finish).max(0.0)).sum()
}

fn try_move(base: &Project, goal: &Goal, m: &Move) -> Result<Tried, Option<Clash>> {
    let mut q = base.clone();
    if !apply(&mut q, m) { return Err(None); }
    q.schedule();
    if q.cycle_warning && !base.cycle_warning { return Err(None); }
    let gain = work_days(base, goal.finish_in(&q), goal.finish_in(base));
    if gain < -0.01 { return Err(None); }
    if gain < 0.01 {
        let feed = feeding(base, goal);
        if pressure(base, goal, &feed) - pressure(&q, goal, &feed) < 0.5 { return Err(None); }
    }
    if let Move::Help { task, res, .. } = m {
        let i = q.index_of_uid(*task).ok_or(None)?;
        let (s, f) = (q.tasks[i].start, q.tasks[i].finish);
        if q.tasks.iter().enumerate().any(|(j, o)| j != i && !o.summary && o.percent < 100 && o.has_resource(*res) && o.start < f && o.finish > s) { return Err(None); }
    }
    if let Some(why) = unsound(base, &q, goal) { return Err((gain >= 0.5).then_some(why)); }
    Ok(Tried { mv: m.clone(), plan: q, gain })
}

fn unsound(base: &Project, q: &Project, goal: &Goal) -> Option<Clash> {
    if q.cycle_warning && !base.cycle_warning { return Some(Clash::new("make the links go round in a loop".into())); }
    let was: HashSet<u32> = base.tasks.iter().filter(|t| t.overallocated).map(|t| t.uid).collect();
    let pairs: Vec<(&Task, Option<&Task>)> = if q.tasks.len() == base.tasks.len() && q.tasks.iter().zip(&base.tasks).all(|(a, b)| a.uid == b.uid) {
        q.tasks.iter().zip(&base.tasks).map(|(a, b)| (a, Some(b))).collect()
    } else {
        let by_uid: std::collections::HashMap<u32, &Task> = base.tasks.iter().map(|t| (t.uid, t)).collect();
        q.tasks.iter().map(|a| (a, by_uid.get(&a.uid).copied())).collect()
    };
    if let Some(today) = goal.today {
        for &(a, b) in &pairs {
            if a.summary || a.percent >= 100 { continue; }
            if (a.actual_start.is_none() && b.is_none_or(|b| a.start < b.start) && a.start.date() < today) || (b.is_none_or(|b| a.finish < b.finish) && a.finish.date() < today) {
                return Some(Clash::new(format!("plan \"{}\" before today", a.name)));
            }
        }
    }
    for &(a, b) in &pairs {
        if Some(a.uid) != goal.task && a.deadline_missed() && !b.is_some_and(|b| b.deadline_missed()) { return Some(Clash::new(format!("make \"{}\" miss its deadline", a.name))); }
        if a.overallocated && a.percent < 100 && !was.contains(&a.uid) {
            let other = a.assignments.iter().find_map(|x| q.tasks.iter().find(|o| o.uid != a.uid && !o.summary && o.overallocated && o.has_resource(x.res) && o.start < a.finish && o.finish > a.start).map(|o| (x.res, o)));
            return Some(match other {
                Some((r, o)) => {
                    let (x, y) = if q.index_of_uid(o.uid) < q.index_of_uid(a.uid) { (o, a) } else { (a, o) };
                    Clash { why: format!("give {} two things to do at once", q.res_by_uid(r).map_or("someone", |r| r.name.as_str())), which: format!("\"{}\" and \"{}\"", x.name, y.name) }
                }
                None => Clash::new(format!("give someone on \"{}\" two things to do at once", a.name)),
            });
        }
    }
    None
}

fn spare(p: &Project, goal: &Goal) -> f64 { work_days(p, goal.finish_in(p), goal.by) }
fn value(p: &Project, moves: &[Move], room: f64) -> f64 { room.min(BUFFER_DAYS) - 0.25 * moves.iter().map(|m| m.risk(p)).sum::<f64>() }
fn same_moves(a: &[Move], b: &[Move]) -> bool { a.len() == b.len() && a.iter().all(|m| b.contains(m)) }

fn search(base: &Project, goal: &Goal, allow: &dyn Fn(&Move) -> bool, tried: &mut usize, limit: usize) -> Vec<Move> {
    let (beam_n, feed, room0) = (match base.tasks.len() { 0..=150 => 4, 151..=400 => 2, _ => 1 }, feeding(base, goal), spare(base, goal));
    let key = |moves: &[Move], plan: &Project, room: f64| value(base, moves, room) - 0.05 * pressure(plan, goal, &feed);
    let (mut beam, mut best): (Vec<(f64, Vec<Move>, Project, f64)>, (f64, Vec<Move>)) = (vec![(0.0, vec![], base.clone(), room0)], (value(base, &[], room0), vec![]));
    for _ in 0..MAX_STEPS {
        let mut next: Vec<(f64, Vec<Move>, Project, f64)> = vec![];
        for (_, picked, cur, room) in &beam {
            if *room >= BUFFER_DAYS { continue; }
            for m in candidates(cur, goal) {
                if *tried >= limit { break; }
                if !allow(&m) || picked.iter().any(|x| x.same_target(&m)) { continue; }
                *tried += 1;
                let Ok(t) = try_move(cur, goal, &m) else { continue };
                let mut moves = picked.clone(); moves.push(t.mv);
                if next.iter().any(|(_, n, ..)| same_moves(n, &moves)) { continue; }
                let r = spare(&t.plan, goal);
                next.push((key(&moves, &t.plan, r), moves, t.plan, r));
            }
        }
        if next.is_empty() { break; }
        for (_, moves, _, room) in &next { let v = value(base, moves, *room); if v > best.0 { best = (v, moves.clone()); } }
        next.sort_by(|a, b| b.0.total_cmp(&a.0));
        if let Some(k) = (0..next.len()).max_by(|&a, &b| next[a].3.total_cmp(&next[b].3)).filter(|&k| k >= beam_n) { next.swap(k, beam_n - 1); }
        next.truncate(beam_n); beam = next;
        if *tried >= limit { break; }
    }
    let mut picked = best.1;
    for k in 0..picked.len() {
        let mut rest = picked.clone(); rest.remove(k);
        let mut top = value(base, &picked, spare(&with_moves(base, &picked), goal));
        for alt in candidates(&with_moves(base, &rest), goal) {
            if alt == picked[k] || !alt.same_target(&picked[k]) || !allow(&alt) { continue; }
            if *tried >= limit + limit / 10 { break; }
            *tried += 1;
            let mut moves = picked.clone(); moves[k] = alt;
            let q = with_moves(base, &moves);
            if unsound(base, &q, goal).is_none() { let v = value(base, &moves, spare(&q, goal)); if v > top + 0.01 { top = v; picked = moves; } }
        }
    }
    prune(base, goal, picked)
}

fn prune(base: &Project, goal: &Goal, mut picked: Vec<Move>) -> Vec<Move> {
    let mut have = spare(&with_moves(base, &picked), goal);
    let (want, mut k) = (have.min(BUFFER_DAYS), picked.len());
    while k > 0 && picked.len() > 1 {
        k -= 1;
        let mut without = picked.clone(); without.remove(k);
        let q = with_moves(base, &without);
        if unsound(base, &q, goal).is_some() { continue; }
        let s = spare(&q, goal);
        if s >= want - 0.01 || (s >= 0.0 && have - s < MIN_GAIN_DAYS - 0.01) { picked = without; have = s; }
    }
    picked
}

pub fn with_moves(base: &Project, moves: &[Move]) -> Project {
    let mut q = base.clone();
    for m in moves { apply(&mut q, m); }
    q.schedule(); q
}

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
            let what = match link.map(|l| l.kind) {
                Some(LinkType::SS) => format!("Start \"{b}\" when \"{a}\" starts, instead of {lag} after"),
                Some(LinkType::FF) => format!("Let \"{b}\" finish when \"{a}\" finishes, instead of {lag} after"),
                Some(LinkType::SF) => format!("Drop the wait of {lag} between the start of \"{a}\" and the finish of \"{b}\""),
                _ => format!("Drop the wait of {lag} between \"{a}\" and \"{b}\""),
            };
            (what, "Only if nothing really has to happen in that time, such as a delivery, drying or an approval.".into())
        }
        Move::Unpin { task, from } => {
            let (kind, date) = before.index_of_uid(*task).map(|i| {
                let t = &before.tasks[i];
                (t.constraint_kind().label().to_lowercase(), t.constraint.map(|c| c.format("%a %-d %b").to_string()).unwrap_or_default())
            }).unwrap_or_default();
            let when = if from.is_some() { "from today" } else { "as soon as it can" };
            (format!("Let \"{}\" start {when} (it's set to \"{kind}\" {date})", name(*task)),
             "Check why that date was set: it may be a delivery or when someone is available.".into())
        }
        Move::Help { task, res, .. } => {
            let (who, group) = before.res_by_uid(*res).map(|r| (r.name.as_str(), r.group.as_str())).unwrap_or_default();
            let (old, new) = match (before.index_of_uid(*task), after.index_of_uid(*task)) {
                (Some(a), Some(b)) => (before.fmt_dur(before.tasks[a].duration), after.fmt_dur(after.tasks[b].duration)),
                _ => (String::new(), String::new()),
            };
            let fit = if same_group(before, *task, *res) { format!("{who} is free then and works in {group}. ") }
                else { format!("{who} is free then: check they can do this work. ") };
            (format!("Add {who} to \"{}\" to share the work: it takes {new} instead of {old}", name(*task)),
             format!("{fit}Someone new needs time to get going, so the gain may be smaller."))
        }
    }
}

fn leaf_cost(p: &Project) -> f64 { p.tasks.iter().filter(|t| !t.summary).map(|t| p.task_cost(t)).sum() }

fn build_fix(base: &Project, goal: &Goal, title: &str, moves: &[Move]) -> Fix {
    let cur = with_moves(base, moves);
    let done = goal.finish_in(&cur);
    let mut steps: Vec<Step> = moves.iter().enumerate().map(|(k, m)| {
        let mut rest = moves.to_vec(); rest.remove(k);
        let without = with_moves(base, &rest);
        let ((what, watch), gain_days) = (describe(&without, &cur, m), work_days(base, done, goal.finish_in(&without)));
        let needed = if gain_days < 0.01 { unsound(base, &without, goal).map(|c| c.words()).unwrap_or_default() } else { String::new() };
        Step { mv: m.clone(), what, watch, gain_days, needed }
    }).collect();
    steps.sort_by(|a, b| b.gain_days.total_cmp(&a.gain_days));
    Fix {
        title: title.into(), steps, late_days: goal.late_days(&cur), gain_days: work_days(base, done, goal.finish_in(base)),
        extra_cost: leaf_cost(&cur) - leaf_cost(base), finish: done, plan: cur, odds: None,
    }
}

pub fn find(p: &Project, goal: &Goal) -> Rescue { find_within(p, goal, SEARCH_WORK) }

fn find_within(p: &Project, goal: &Goal, work: usize) -> Rescue {
    let mut base = p.clone(); base.schedule();
    let (finish, late) = (goal.finish_in(&base), goal.late_days(&base));
    let mut out = Rescue {
        goal: goal.clone(), goal_name: goal.what(&base), finish, late_days: late, odds: None, fixes: vec![],
        tried: 0, overdue: goal.today.map_or(0, |d| count_overdue(&base, d)), held_back: vec![], held: vec![], cut_short: false,
    };
    if late <= 0.0 { return out; }
    let (mut tried, n) = (0, base.tasks.len().max(1));
    let limit = (work / (n * n)).max(MIN_TRIES);
    let all = search(&base, goal, &|_| true, &mut tried, limit);
    let mut lists: Vec<(&str, Vec<Move>)> = vec![("Recommended", all.clone())];
    if all.iter().any(Move::is_help) { lists.push(("Without adding people", search(&base, goal, &|m| !m.is_help(), &mut tried, limit))); }
    if all.iter().any(Move::is_overlap) { lists.push(("Without overlapping tasks", search(&base, goal, &|m| !m.is_overlap(), &mut tried, limit))); }

    let (need, mut held, all_singles) = (late + BUFFER_DAYS, Vec::<(Clash, usize)>::new(), candidates(&base, goal));
    let more = limit.saturating_sub(tried).max(limit / 4);
    out.cut_short |= all_singles.len() > more;
    let mut singles: Vec<Tried> = all_singles.iter().take(more).filter_map(|m| {
        tried += 1;
        match try_move(&base, goal, m) {
            Ok(t) => Some(t),
            Err(Some(why)) => {
                let q = with_moves(&base, std::slice::from_ref(m));
                out.held.push(Held { what: describe(&base, &q, m).0, gain_days: work_days(&base, goal.finish_in(&q), goal.finish_in(&base)), clash: why.clone() });
                match held.iter_mut().find(|h| h.0.why == why.why) { Some(h) => h.1 += 1, None => held.push((why, 1)) }
                None
            }
            Err(None) => None,
        }
    }).filter(|t| t.gain >= 0.01).collect();
    held.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.why.cmp(&b.0.why)));
    out.held_back = held;
    out.held.sort_by(|a, b| b.gain_days.total_cmp(&a.gain_days));
    let score = |t: &Tried| t.gain.min(need) - 0.25 * t.mv.risk(&base);
    singles.sort_by(|a, b| score(b).total_cmp(&score(a)));
    let mut kept: Vec<Move> = vec![];
    singles.retain(|s| { let dup = kept.iter().any(|m| m.same_target(&s.mv)); kept.push(s.mv.clone()); !dup });
    for s in singles.into_iter().take(4) { lists.push(("", vec![s.mv])); }

    let mut seen: Vec<Vec<Move>> = vec![];
    for (title, moves) in lists {
        if moves.is_empty() || seen.iter().any(|s| same_moves(s, &moves)) { continue; }
        seen.push(moves.clone()); out.fixes.push(build_fix(&base, goal, title, &moves));
    }
    out.fixes.sort_by(|a, b| b.meets().cmp(&a.meets()).then(a.late_days.total_cmp(&b.late_days)).then(a.steps.len().cmp(&b.steps.len())));
    out.fixes.truncate(5); out.cut_short |= tried >= limit; out.tried = tried;
    out
}

pub fn chance(plan: &Project, goal: &Goal, runs: usize) -> f64 {
    match goal.task.and_then(|u| plan.index_of_uid(u)) {
        Some(i) => {
            let mut q = plan.clone(); for t in &mut q.tasks { t.deadline = None; }
            q.tasks[i].deadline = Some(goal.by); let uid = q.tasks[i].uid;
            forecast::run(&q, runs, Spread::Some, |_| true).deadlines.iter().find(|d| d.uid == uid).map_or(0.0, |d| d.chance)
        }
        None => forecast::run(plan, runs, Spread::Some, |_| true).chance_by(goal.by),
    }
}
pub fn add_odds(p: &Project, r: &mut Rescue, runs: usize, mut progress: impl FnMut(f64)) {
    let total = (r.fixes.len() + 1) as f64;
    r.odds = Some(chance(p, &r.goal, runs)); progress(1.0 / total);
    let goal = r.goal.clone();
    for (k, f) in r.fixes.iter_mut().enumerate() { f.odds = Some(chance(&f.plan, &goal, runs)); progress((k + 2) as f64 / total); }
    rank(r);
}
fn rank(r: &mut Rescue) {
    let (bucket, hd) = (|f: &Fix| (f.odds.unwrap_or(0.0) * 20.0).floor() as i64, |d: f64| (d * 2.0).round() as i64);
    r.fixes.sort_by(|a, b| {
        bucket(b).cmp(&bucket(a)).then(b.meets().cmp(&a.meets())).then(hd(a.late_days).cmp(&hd(b.late_days)))
            .then(a.steps.len().cmp(&b.steps.len())).then(a.extra_cost.max(0.0).total_cmp(&b.extra_cost.max(0.0)))
            .then(b.odds.unwrap_or(0.0).total_cmp(&a.odds.unwrap_or(0.0)))
    });
    for (k, f) in r.fixes.iter_mut().enumerate() { if k == 0 { f.title = "Recommended".into(); } else if f.title == "Recommended" { f.title.clear(); } }
}

pub fn apply_all(p: &mut Project, moves: &[Move]) -> usize { moves.iter().filter(|m| apply(p, m)).count() }
pub fn days_words(d: f64) -> String { let r = (d * 2.0).round() / 2.0; if (r - 1.0).abs() < 1e-9 { "1 working day".into() } else { format!("{} working days", fmt_num(r)) } }
pub fn cut_short_note(r: &Rescue) -> Option<String> {
    r.cut_short.then(|| format!("The plan is large, so PlanDeck stopped looking after {} changes: there may be better options than these.", r.tried))
}
fn fmt_dt(x: NaiveDateTime) -> String { x.format("%a %-d %b %Y").to_string() }
fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str()) }

pub fn text(r: &Rescue, p: &Project) -> String {
    let (mut s, odds) = (String::new(), |o: Option<f64>| o.map(|c| format!(" ({})", forecast::odds_words(c))).unwrap_or_default());
    if let Some(n) = overdue_note(r.overdue) { s.push_str(&format!("Note: {n}\n\n")); }
    if let Some(n) = cut_short_note(r).filter(|_| !r.on_track()) { s.push_str(&format!("Note: {n}\n\n")); }
    if r.on_track() { s.push_str(&format!("{} is on track: done {} for {}{}.\n", cap(&r.goal_name), fmt_dt(r.finish), fmt_dt(r.goal.by), odds(r.odds))); return s; }
    s.push_str(&format!("{} is {} late: done {}, needed by {}{}.\n", cap(&r.goal_name), days_words(r.late_days), fmt_dt(r.finish), fmt_dt(r.goal.by), odds(r.odds)));
    if r.fixes.is_empty() {
        s.push_str("\nNo change PlanDeck can try brings it in. Shorten or remove tasks on the critical path, or move the date.\n");
        if let Some(h) = held_back_note(r) { s.push_str(&format!("{h}\n")); }
        return s;
    }
    if r.none_meets() { if let Some(f) = r.fixes.first() { s.push_str(&format!("None of the changes PlanDeck can try gets it done by then. The closest is option A: done {}, {} sooner.\n", fmt_dt(f.finish), days_words(f.gain_days))); } }
    for (k, f) in r.fixes.iter().enumerate() {
        let (letter, title) = ((b'A' + k as u8) as char, if f.title.is_empty() { String::new() } else { format!("{}: ", f.title) });
        let result = if f.meets() { "on time".into() } else { format!("still {} late", days_words(f.late_days)) };
        let cost = match cost_words(f.extra_cost, &p.currency) { c if c.is_empty() => c, c => format!(", {c}") };
        s.push_str(&format!("\n{letter}. {title}done {} ({result}){}{cost}\n", fmt_dt(f.finish), odds(f.odds)));
        for st in &f.steps { s.push_str(&format!("   - {} ({})\n     {}\n", st.what, st.worth(), st.watch)); }
    }
    if let Some(h) = held_back_note(r) { s.push_str(&format!("\n{h}\n")); }
    s
}
pub fn brief(r: &Rescue, p: &Project) -> String {
    let mut s = text(r, p);
    if !r.held.is_empty() {
        s.push_str("\nThe changes PlanDeck held back, one by one:\n");
        for h in r.held.iter().take(12) { s.push_str(&format!("- {} ({} sooner on its own), but it would {}\n", h.what, days_words(h.gain_days), h.clash.words())); }
        if r.held.len() > 12 { s.push_str(&format!("- and {} more\n", r.held.len() - 12)); }
    }
    s
}

#[derive(Clone, Debug)]
pub struct Verdict {
    pub name: String, pub now: NaiveDateTime, pub sooner: f64,
    pub by: Option<NaiveDateTime>, pub late_days: f64, pub clash: Option<Clash>,
}
pub fn judge(base: &Project, changed: &Project, goal: &Goal, dated: bool) -> Verdict {
    let mut goal = goal.clone();
    if goal.task.is_some_and(|u| changed.index_of_uid(u).is_none()) { goal.task = None; }
    let (was, now) = (goal.finish_in(base), goal.finish_in(changed));
    Verdict { name: goal.what(changed), now, sooner: work_days(base, now, was), by: dated.then_some(goal.by), late_days: goal.late_days(changed), clash: unsound(base, changed, &goal) }
}
impl Verdict {
    pub fn headline(&self) -> String {
        let moved = if self.sooner >= 0.25 { format!("would be done {}, {} sooner", fmt_dt(self.now), days_words(self.sooner)) }
            else if self.sooner <= -0.25 { format!("would be done {}, {} later", fmt_dt(self.now), days_words(-self.sooner)) }
            else { format!("would still be done {}", fmt_dt(self.now)) };
        let date = match self.by {
            Some(by) if self.now <= by => " (on time)".into(),
            Some(by) => format!(" (still {} late for {})", days_words(self.late_days), fmt_dt(by)),
            None => String::new(),
        };
        format!("{} {moved}{date}.", cap(&self.name))
    }
    pub fn warning(&self) -> Option<String> { self.clash.as_ref().map(|c| format!("But they would {}.", c.words())) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forecast::Rng;
    use chrono::Duration;
    use LinkType::*;

    trait RngExt { fn below(&mut self, n: u64) -> u64; fn chance(&mut self, pct: u64) -> bool; }
    impl RngExt for Rng {
        fn below(&mut self, n: u64) -> u64 { self.next_u64() % n.max(1) }
        fn chance(&mut self, pct: u64) -> bool { self.below(100) < pct }
    }
    type Row<'a> = (u32, &'a str, f64, &'a [(usize, LinkType, f64)], &'a [u32], u8);
    fn d(s: &str) -> NaiveDate { NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap() }
    fn sample() -> Project { Project::sample(d("2026-12-08")) }
    fn uid(p: &Project, name: &str) -> u32 { p.tasks.iter().find(|t| t.name == name).unwrap().uid }

    fn plan(start: &str, res: &[(&str, &str, f64, f64)], rows: &[Row]) -> Project {
        let mut p = Project::new_blank(d(start));
        for &(n, g, rate, mu) in res { let mut r = Resource::new(p.alloc_res_uid(), n); (r.group, r.rate, r.max_units) = (g.into(), rate, mu); p.resources.push(r); }
        for &(lvl, name, days, _, res, _) in rows {
            let dur = (days * DAY_MIN as f64) as i64;
            let mut t = Task::new(p.alloc_uid(), name, dur); t.level = lvl;
            t.assignments = res.iter().map(|&r| Assignment::new(r, 1.0, dur)).collect(); p.tasks.push(t);
        }
        for (i, &(_, _, _, preds, _, _)) in rows.iter().enumerate() {
            for &(id, kind, lag) in preds { let pu = p.tasks[id - 1].uid; p.tasks[i].preds.push(Link { pred: pu, kind, lag: (lag * DAY_MIN as f64) as i64 }); }
        }
        p.schedule();
        for (i, &(_, _, _, _, _, pct)) in rows.iter().enumerate() { if pct > 0 { p.set_percent(i, pct); } }
        p.schedule(); p
    }
    fn chain() -> Project {
        plan("2026-03-02", &[("Ana", "Dev", 50.0, 1.0), ("Ben", "Dev", 50.0, 1.0), ("Cleo", "Dev", 50.0, 1.0)], &[
            (1, "Design", 5.0, &[], &[1], 0), (1, "Build", 10.0, &[(1, FS, 0.0)], &[2], 0), (1, "Test", 5.0, &[(2, FS, 0.0)], &[2], 0),
        ])
    }
    fn software() -> Project {
        let mut p = plan("2026-12-07", &[
            ("Ana", "Dev", 60.0, 1.0), ("Ben", "Dev", 60.0, 1.0), ("Cleo", "Dev", 55.0, 1.0),
            ("Dina", "QA", 50.0, 1.0), ("Eli", "QA", 50.0, 0.5), ("Fay", "Design", 70.0, 1.0), ("SecCo", "Vendors", 120.0, 1.0),
        ], &[
            (1, "Design", 0.0, &[], &[], 0), (2, "UX research", 5.0, &[], &[6], 100), (2, "Mockups", 5.0, &[(2, FS, 0.0)], &[6], 40),
            (1, "Build", 0.0, &[], &[], 0), (2, "API", 10.0, &[(3, FS, 0.0)], &[1], 0), (2, "Web app", 12.0, &[(3, FS, 0.0)], &[2], 0),
            (2, "Integration", 4.0, &[(5, FS, 0.0), (6, FS, 0.0)], &[1, 2], 0), (1, "QA", 0.0, &[], &[], 0),
            (2, "Test plan", 3.0, &[(3, FS, 0.0)], &[4], 0), (2, "Testing", 8.0, &[(7, FS, 0.0), (9, FS, 0.0)], &[4], 0),
            (2, "Fix bugs", 5.0, &[(10, SS, 3.0)], &[2], 0), (2, "Security review", 5.0, &[(7, FS, 5.0)], &[7], 0),
            (1, "Launch", 0.0, &[], &[], 0), (2, "Release", 0.0, &[(10, FS, 0.0), (11, FS, 0.0), (12, FS, 0.0)], &[], 0),
        ]);
        let rel = p.tasks.len() - 1; p.tasks[rel].deadline = Some(p.tasks[rel].finish - Duration::days(9)); p.schedule(); p
    }
    fn construction() -> Project {
        let mut p = plan("2026-12-07", &[
            ("Crew A", "Builders", 80.0, 1.0), ("Crew B", "Builders", 80.0, 1.0),
            ("Sparky", "Electrical", 90.0, 1.0), ("Pipes", "Plumbing", 90.0, 1.0), ("Inspector", "Council", 0.0, 1.0),
        ], &[
            (1, "Structure", 0.0, &[], &[], 0), (2, "Foundation", 5.0, &[], &[1], 0), (2, "Concrete cure", 7.0, &[(2, FS, 0.0)], &[], 0),
            (2, "Framing", 10.0, &[(3, FS, 0.0)], &[1], 0), (2, "Roof", 5.0, &[(4, FS, 0.0)], &[2], 0), (1, "Services", 0.0, &[], &[], 0),
            (2, "Electrical rough-in", 6.0, &[(4, FS, 0.0)], &[3], 0), (2, "Plumbing rough-in", 5.0, &[(4, FS, 0.0)], &[4], 0),
            (2, "Inspection", 1.0, &[(7, FS, 0.0), (8, FS, 2.0)], &[5], 0), (2, "Drywall", 8.0, &[(9, FS, 0.0), (5, FS, 0.0)], &[2], 0),
            (2, "Paint", 4.0, &[(10, FS, 2.0)], &[1], 0), (2, "Handover", 0.0, &[(11, FS, 0.0)], &[], 0),
        ]);
        p.tasks[2].task_type = TaskType::FixedDuration;
        let c = p.tasks[8].start + Duration::days(3); p.set_constraint(8, ConstraintType::Snet, Some(c));
        p.tasks[0].deadline = Some(p.tasks[0].finish - Duration::days(5)); p.schedule(); p
    }
    fn random_plan(rng: &mut Rng, n: usize) -> Project {
        let (mut p, groups, nres) = (Project::new_blank(d("2026-11-02")), ["Dev", "QA", "Ops", ""], 2 + rng.below(6) as usize);
        for k in 0..nres {
            let mut r = Resource::new(p.alloc_res_uid(), &format!("P{k}"));
            let ng = if rng.chance(20) { 4 } else { 3 };
            (r.group, r.rate, r.max_units) = (groups[rng.below(ng) as usize].into(), 40.0 + rng.below(60) as f64, if rng.chance(15) { 0.5 } else { 1.0 });
            p.resources.push(r);
        }
        let mut level = 1;
        for k in 0..n {
            let summary = k + 1 < n && rng.chance(12);
            if summary { level = 1; }
            let days = if summary || rng.chance(8) { 0 } else { 1 + rng.below(10) as i64 };
            let mut t = Task::new(p.alloc_uid(), &format!("T{k}"), days * DAY_MIN); t.level = level;
            if summary { level = 2; }
            else if days > 0 && !rng.chance(10) {
                let a = 1 + rng.below(nres as u64) as u32; t.assignments.push(Assignment::new(a, 1.0, days * DAY_MIN));
                if rng.chance(20) { let b = 1 + rng.below(nres as u64) as u32; if b != a { t.assignments.push(Assignment::new(b, 1.0, days * DAY_MIN)); } }
            } else if days > 0 && rng.chance(50) { t.task_type = TaskType::FixedDuration; }
            p.tasks.push(t);
        }
        let uids: Vec<u32> = p.tasks.iter().map(|t| t.uid).collect();
        for k in 1..n {
            let extra = if rng.chance(25) { 3 } else { 1 };
            let links = if rng.chance(15) { 0 } else { 1 + rng.below(extra) };
            for _ in 0..links {
                let j = k - 1 - rng.below(k.min(6) as u64) as usize;
                if p.tasks[k].preds.iter().any(|l| l.pred == uids[j]) { continue; }
                let kind = match rng.below(10) { 0 => SS, 1 => FF, _ => FS };
                let lag = match rng.below(10) { 0 | 1 => (1 + rng.below(5) as i64) * DAY_MIN, 2 => -DAY_MIN, _ => 0 };
                p.tasks[k].preds.push(Link { pred: uids[j], kind, lag });
            }
        }
        p.schedule();
        for k in 0..n {
            if p.tasks[k].summary { continue; }
            if rng.chance(8) { let c = p.tasks[k].start + Duration::days(rng.below(6) as i64); p.set_constraint(k, ConstraintType::Snet, Some(c)); }
            if rng.chance(6) { p.tasks[k].deadline = Some(p.tasks[k].finish + Duration::days(rng.below(10) as i64 - 6)); }
            if k < n / 5 && rng.chance(60) && p.tasks[k].duration > 0 { p.set_percent(k, [100, 50, 20][rng.below(3) as usize]); }
            if rng.chance(3) { p.tasks[k].mode = TaskMode::Manual; p.tasks[k].manual_start = Some(p.tasks[k].start); }
        }
        p.schedule(); p
    }
    fn check(base: &Project, r: &Rescue, label: &str) -> Vec<String> {
        let (goal, mut bad, people) = (&r.goal, vec![], base.tasks.iter().any(|t| !t.summary && work_units(base, t) > 0.0));
        for (k, f) in r.fixes.iter().enumerate() {
            let (tag, mut q) = (format!("{label} option {}", (b'A' + k as u8) as char), base.clone());
            let n = apply_all(&mut q, &f.moves()); q.schedule();
            if n != f.steps.len() { bad.push(format!("{tag}: only {n} of {} changes apply", f.steps.len())); }
            if goal.finish_in(&q) != f.finish { bad.push(format!("{tag}: applying gives {} not {}", goal.finish_in(&q), f.finish)); }
            if (goal.late_days(&q) - f.late_days).abs() > 0.01 { bad.push(format!("{tag}: late {} vs {}", goal.late_days(&q), f.late_days)); }
            if unsound(base, &q, goal).is_some() { bad.push(format!("{tag}: not sound (cycle, missed deadline or double booking)")); }
            if f.gain_days <= 0.0 { bad.push(format!("{tag}: gains {}", f.gain_days)); }
            for (i, st) in f.steps.iter().enumerate() {
                if st.gain_days <= 0.0 && st.needed.is_empty() { bad.push(format!("{tag}: step worth {} and not needed: {}", st.gain_days, st.what)); }
                if f.steps[i + 1..].iter().any(|o| o.mv.same_target(&st.mv)) { bad.push(format!("{tag}: same link or task changed twice")); }
                match &st.mv {
                    Move::Overlap { owner, pred, .. } => {
                        let (oi, pi) = (base.index_of_uid(*owner).unwrap(), base.index_of_uid(*pred).unwrap());
                        if base.tasks[oi].preds.iter().find(|l| l.pred == *pred).unwrap().lag > 0 { bad.push(format!("{tag}: overlap across a wait: {}", st.what)); }
                        if is_wait(base, oi, people) || is_wait(base, pi, people) { bad.push(format!("{tag}: overlap with a wait task: {}", st.what)); }
                    }
                    Move::Help { task, res, .. } => {
                        let (i, r) = (base.index_of_uid(*task).unwrap(), base.res_by_uid(*res).unwrap());
                        if base.tasks[i].assignments.iter().filter_map(|a| base.res_by_uid(a.res)).any(|o| !o.group.is_empty()) && !same_group(base, *task, *res) {
                            bad.push(format!("{tag}: {} from another group: {}", r.name, st.what));
                        }
                    }
                    _ => {}
                }
            }
            if r.fixes[..k].iter().any(|o| same_moves(&o.moves(), &f.moves())) { bad.push(format!("{tag}: same as an earlier option")); }
        }
        if r.none_meets() && !r.fixes.is_empty() {
            let closest = r.fixes.iter().map(|f| f.late_days).fold(f64::MAX, f64::min);
            if r.fixes[0].late_days > closest + 0.5 && r.fixes[0].odds.unwrap_or(0.0) < 0.05 { bad.push(format!("{label}: option A {} late, closest {closest}", r.fixes[0].late_days)); }
        }
        bad
    }

    #[test] fn a_search_cut_short_still_gives_its_best_and_says_so() {
        let mut rng = Rng(11);
        let (p, goal, full) = (0..40).map(|_| {
            let p = random_plan(&mut rng, 30); let g = Goal::project_by(&p, p.finish_date().date() - Duration::days(15)); let f = find(&p, &g); (p, g, f)
        }).find(|(.., f)| f.tried > MIN_TRIES * 3 && !f.fixes.is_empty()).unwrap();
        assert!(!full.cut_short && cut_short_note(&full).is_none());
        let r = find_within(&p, &goal, 0);
        assert!(r.cut_short, "{} tries", r.tried);
        assert!(r.tried < full.tried && r.tried <= MIN_TRIES * 2, "{} tries", r.tried);
        assert!(text(&r, &p).contains("stopped looking"), "{}", text(&r, &p));
        for f in &r.fixes { assert_eq!(with_moves(&p, &f.moves()).finish_date(), f.finish); }
    }
    #[test] fn finds_options_that_meet_the_date_and_keeps_them_minimal() {
        let p = chain(); let goal = Goal::project_by(&p, d("2026-03-24"));
        assert!((goal.late_days(&p) - 3.0).abs() < 1e-6);
        let r = find(&p, &goal); assert!(!r.fixes.is_empty());
        let best = &r.fixes[0];
        assert!(best.meets(), "{}", text(&r, &p)); assert!(best.plan.finish_date() <= goal.by);
        assert_eq!(best.steps.len(), 1, "{}", text(&r, &p));
        let mut q = p.clone(); apply_all(&mut q, &best.moves()); q.schedule(); assert_eq!(q.finish_date(), best.finish);
    }
    #[test] fn a_helper_must_be_free_and_shares_the_work() {
        let mut p = chain(); let build = p.tasks[1].uid; let m = Move::Help { task: build, res: 3, units: 1.0 };
        let t = try_move(&p, &Goal::project_by(&p, d("2026-03-02")), &m).ok().expect("Cleo is free");
        let i = t.plan.index_of_uid(build).unwrap();
        assert_eq!(t.plan.tasks[i].duration, 5 * DAY_MIN); assert_eq!(t.plan.task_work(&t.plan.tasks[i]), 10 * DAY_MIN);
        let mut other = Task::new(p.alloc_uid(), "Other work", 20 * DAY_MIN); other.assignments = vec![Assignment::new(3, 1.0, 20 * DAY_MIN)];
        p.tasks.push(other); p.schedule();
        assert!(try_move(&p, &Goal::project_by(&p, d("2026-03-02")), &m).is_err());
    }
    #[test] fn waits_and_pinned_dates_are_offered() {
        let mut p = chain(); p.tasks[1].preds[0].lag = 2 * DAY_MIN;
        let snet = p.calendar().day_start(d("2026-04-01")); p.set_constraint(2, ConstraintType::Snet, Some(snet)); p.schedule();
        let (goal, test) = (Goal::project_by(&p, p.finish_date().date() - Duration::days(1)), p.tasks[2].uid);
        assert!(candidates(&p, &goal).contains(&Move::Unpin { task: test, from: None }));
        let q = with_moves(&p, &[Move::Unpin { task: test, from: None }]);
        assert!(candidates(&q, &goal).contains(&Move::CutLag { owner: p.tasks[1].uid, pred: p.tasks[0].uid }));
    }
    #[test] fn the_default_goal_is_a_missed_deadline_or_else_the_baseline() {
        let mut p = Project::sample(d("2026-03-16")); let g = default_goal(&p).as_of(d("2026-03-16"));
        assert_eq!(g.task, None); assert_eq!(g.by.date(), p.tasks.iter().filter_map(|t| t.baseline.map(|b| b.1)).max().unwrap().date());
        let r = find(&p, &g); assert!(r.fixes.iter().any(Fix::meets), "{}", text(&r, &p));
        let last = p.tasks.len() - 1; p.tasks[last].deadline = Some(p.tasks[last].finish - Duration::days(3)); p.schedule();
        assert_eq!(default_goal(&p).as_of(d("2026-03-16")).task, Some(p.tasks[last].uid));
    }
    #[test] fn an_overlap_never_hides_a_dropped_wait() {
        let p = sample(); let (install, order) = (uid(&p, "Install network and phones"), uid(&p, "Order network equipment"));
        let c = candidates(&p, &Goal::project_by(&p, p.finish_date().date() - Duration::days(7)));
        assert!(c.contains(&Move::CutLag { owner: install, pred: order }), "{c:?}");
        assert!(!c.iter().any(|m| matches!(m, Move::Overlap { owner, pred, .. } if *owner == install && *pred == order)), "{c:?}");
    }
    #[test] fn helpers_do_the_same_kind_of_work() {
        let p = sample(); let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(14));
        let q = with_moves(&p, &candidates(&p, &goal));
        for plan in [&p, &q] { for m in candidates(plan, &goal) { if let Move::Help { task, res, .. } = m {
            assert!(same_group(plan, task, res), "{} helping on {}", plan.res_by_uid(res).unwrap().name, plan.tasks[plan.index_of_uid(task).unwrap()].name);
        } } }
    }
    #[test] fn as_close_as_a_sound_plan_gets() {
        let p = sample(); let r = find(&p, &Goal::project_by(&p, p.finish_date().date() - Duration::days(7)));
        assert!((r.fixes[0].late_days - 1.0).abs() < 0.01, "{}", text(&r, &p));
        let (delivery, order) = (uid(&p, "Furniture delivery"), uid(&p, "Order furniture"));
        assert!(!r.fixes.iter().any(|f| f.moves().contains(&Move::CutLag { owner: delivery, pred: order })), "{}", text(&r, &p));
        for f in &r.fixes {
            assert!(f.steps.iter().all(|s| s.gain_days > 0.0), "{}", text(&r, &p));
            for (k, s) in f.steps.iter().enumerate() { assert!(!f.steps[k + 1..].iter().any(|o| o.mv.same_target(&s.mv)), "{}", text(&r, &p)); }
        }
        let singles: Vec<&Move> = r.fixes.iter().filter(|f| f.steps.len() == 1).map(|f| &f.steps[0].mv).collect();
        for (k, m) in singles.iter().enumerate() { assert!(!singles[k + 1..].iter().any(|o| o.same_target(m)), "{}", text(&r, &p)); }
    }
    #[test] fn when_nothing_makes_it_the_closest_comes_first() {
        let p = sample(); let mut r = find(&p, &Goal::project_by(&p, p.finish_date().date() - Duration::days(14)));
        add_odds(&p, &mut r, 100, |_| {});
        assert!(r.none_meets(), "{}", text(&r, &p));
        let closest = r.fixes.iter().map(|f| f.late_days).fold(f64::MAX, f64::min);
        assert!((r.fixes[0].late_days - closest).abs() < 0.5, "{}", text(&r, &p));
        assert!(text(&r, &p).contains("The closest is option A"));
    }
    #[test] fn a_freed_date_never_lands_in_the_past() {
        let mut p = plan("2026-12-07", &[("Ana", "Dev", 50.0, 1.0), ("Ben", "Dev", 50.0, 1.0)], &[
            (1, "Build", 25.0, &[], &[1], 80), (1, "Review", 3.0, &[], &[2], 0), (1, "Ship", 2.0, &[(1, FS, 0.0), (2, FS, 0.0)], &[2], 0),
        ]);
        let (today, fnet) = (d("2027-01-04"), p.calendar().day_end(d("2027-01-25")));
        p.set_constraint(1, ConstraintType::Fnet, Some(fnet)); p.schedule();
        let goal = Goal::project_by(&p, p.finish_date().date() - Duration::days(7)).as_of(today);
        let (r, review) = (find(&p, &goal), uid(&p, "Review")); let best = r.fixes.first().expect("an option");
        assert!(best.steps.iter().any(|s| matches!(s.mv, Move::Unpin { task, from: Some(_) } if task == review)), "{}", text(&r, &p));
        assert!(best.plan.tasks[1].start.date() >= today, "{}", text(&r, &p));
        assert!(text(&r, &p).contains("start from today"));
        let r0 = find(&p, &Goal { today: None, ..goal });
        assert!(r0.fixes.iter().any(|f| f.moves().contains(&Move::Unpin { task: review, from: None })), "{}", text(&r0, &p));
    }
    #[test] fn a_plan_with_work_left_in_the_past_says_so() {
        let p = sample(); assert_eq!(count_overdue(&p, d("2026-11-01")), 0);
        let n = count_overdue(&p, d("2027-06-01"));
        assert!(n > 0); assert!(overdue_note(n).unwrap().contains("before today"));
        assert_eq!(cost_words(-240.0, "$"), "$240.00 less"); assert_eq!(cost_words(0.2, "$"), "");
    }
    #[test] fn waits_are_not_overlapped() {
        let p = construction(); let cure = p.index_of_uid(uid(&p, "Concrete cure")).unwrap();
        for g in [default_goal(&p), Goal::project_by(&p, p.finish_date().date() - Duration::days(10))] {
            let r = find(&p, &g); assert!(!r.fixes.is_empty());
            for f in &r.fixes { for s in &f.steps { if let Move::Overlap { owner, pred, .. } = s.mv {
                assert!(owner != p.tasks[cure].uid && pred != p.tasks[cure].uid, "{}", text(&r, &p));
            } } }
        }
    }
    #[test] fn starting_early_doesnt_give_the_same_person_two_tasks_at_once() {
        let p = software(); let r = find(&p, &default_goal(&p));
        let (integ, web) = (uid(&p, "Integration"), uid(&p, "Web app"));
        for f in &r.fixes { assert!(!f.moves().iter().any(|m| matches!(m, Move::Overlap { owner, pred, .. } if *owner == integ && *pred == web)), "{}", text(&r, &p)); }
        assert!(r.fixes[0].meets(), "{}", text(&r, &p));
        let mv = Move::CutLag { owner: uid(&p, "Fix bugs"), pred: uid(&p, "Testing") };
        assert_eq!(describe(&p, &with_moves(&p, std::slice::from_ref(&mv)), &mv).0, "Start \"Fix bugs\" when \"Testing\" starts, instead of 3 days after");
    }
    #[test] fn the_assistant_hears_what_was_held_back() {
        let p = software(); let r = find(&p, &default_goal(&p).as_of(d("2026-12-07"))); let b = brief(&r, &p);
        assert!(b.starts_with(&text(&r, &p)), "{b}");
        assert!(!r.held.is_empty() && r.held.windows(2).all(|w| w[0].gain_days >= w[1].gain_days), "{b}");
        assert!(b.contains("The changes PlanDeck held back, one by one:\n- "), "{b}");
        assert!(b.contains("two things to do at once (\""), "{b}");
    }
    #[test] fn three_chains_that_finish_together() {
        let res = [("A", "G", 10.0, 1.0), ("B", "G", 10.0, 1.0), ("C", "G", 10.0, 1.0), ("D", "G", 10.0, 1.0), ("E", "G", 10.0, 1.0), ("F", "G", 10.0, 1.0)];
        let p = plan("2026-12-07", &res, &[
            (1, "A1", 5.0, &[], &[1], 0), (1, "A2", 5.0, &[(1, FS, 0.0)], &[2], 0), (1, "B1", 5.0, &[], &[3], 0),
            (1, "B2", 5.0, &[(3, FS, 0.0)], &[4], 0), (1, "C1", 5.0, &[], &[5], 0), (1, "C2", 5.0, &[(5, FS, 0.0)], &[6], 0),
            (1, "Done", 0.0, &[(2, FS, 0.0), (4, FS, 0.0), (6, FS, 0.0)], &[], 0),
        ]);
        let r = find(&p, &Goal::project_by(&p, p.finish_date().date() - Duration::days(2)));
        assert!(r.fixes.first().is_some_and(|f| f.meets() && f.steps.len() == 3), "{}", text(&r, &p));
    }
    #[test] fn random_plans_hold_up() {
        let (mut rng, mut problems) = (Rng(7), vec![]);
        for seed in 0..60u64 {
            let n = 4 + rng.below(30) as usize;
            let p = random_plan(&mut rng, n);
            let today = p.tasks[0].start.date() + Duration::days(rng.below(30) as i64);
            let goals = [default_goal(&p), Goal::project_by(&p, p.finish_date().date() - Duration::days(1 + rng.below(20) as i64)).as_of(today)];
            for (gk, g) in goals.iter().enumerate() {
                let r = find(&p, g); let b = check(&p, &r, &format!("seed {seed} goal {gk}"));
                if !b.is_empty() { problems.push(format!("{}\n{}", b.join("\n"), text(&r, &p))); }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n----\n"));
    }
}
