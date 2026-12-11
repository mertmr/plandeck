//! Monte Carlo schedule forecast using Best/Worst case Number custom fields.

use crate::model::*;
use chrono::NaiveDateTime;

pub const RUNS: usize = 2000;
pub const BEST_NAME: &str = "Best case (days)";
pub const WORST_NAME: &str = "Worst case (days)";
const BEST_ALIASES: &[&str] = &[BEST_NAME, "Best case", "Optimistic", "Optimistic (days)"];
const WORST_ALIASES: &[&str] = &[WORST_NAME, "Worst case", "Pessimistic", "Pessimistic (days)"];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Spread { Exact, #[default] Some, Lots }

impl Spread {
    pub fn label(self) -> &'static str {
        match self {
            Spread::Exact => "Exactly as planned",
            Spread::Some => "A little (−10% to +30%)",
            Spread::Lots => "A lot (−20% to +80%)",
        }
    }
    fn factors(self) -> (f64, f64) {
        match self { Spread::Exact => (1.0, 1.0), Spread::Some => (0.9, 1.3), Spread::Lots => (0.8, 1.8) }
    }
}

fn field_index(p: &Project, names: &[&str]) -> Option<usize> {
    p.custom_fields.iter().position(|c| c.numeric && names.iter().any(|n| c.name.trim().eq_ignore_ascii_case(n)))
}

pub fn ensure_fields(p: &mut Project) -> Result<(usize, usize), String> {
    let mut ensure = |aliases: &[&str]| -> Result<usize, String> {
        if let Some(k) = field_index(p, aliases) { return Ok(k); }
        let id = (87u16..=91).chain(302..=316)
            .find(|&id| !p.custom_fields.iter().any(|c| c.field_id == 0x0B40_0000 + id as u32))
            .ok_or("All 20 Number fields are already used")?;
        p.custom_fields.push(CustomField {
            name: aliases[0].into(),
            field: task_field_name(id).unwrap_or_else(|| format!("Number{id}")),
            field_id: 0x0B40_0000 + id as u32,
            numeric: true,
        });
        Ok(p.custom_fields.len() - 1)
    };
    Ok((ensure(BEST_ALIASES)?, ensure(WORST_ALIASES)?))
}

pub fn range_of(p: &Project, i: usize) -> Option<(i64, i64, i64)> {
    let mpd = p.minutes_per_day as f64;
    let num = |aliases| field_index(p, aliases)
        .and_then(|k| p.custom_value(i, k).trim().replace(',', ".").parse::<f64>().ok())
        .map(|d| (d * mpd).round() as i64);
    let (b, w) = (num(BEST_ALIASES), num(WORST_ALIASES));
    if b.is_none() && w.is_none() { return None; }
    let likely = p.tasks[i].duration;
    Some((b.unwrap_or(likely).min(likely).max(0), likely, w.unwrap_or(likely).max(likely)))
}

/// SplitMix64 PRNG (shared with recovery tests).
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn next_f64(&mut self) -> f64 { (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64 }
    fn triangular(&mut self, a: f64, b: f64, c: f64) -> f64 {
        if c - a < 1e-9 { return b; }
        let (u, f) = (self.next_f64(), (b - a) / (c - a));
        if u < f { a + ((c - a) * (b - a) * u).sqrt() } else { c - ((c - a) * (c - b) * (1.0 - u)).sqrt() }
    }
}

#[derive(Clone, Debug)]
pub struct Driver { pub uid: u32, pub name: String, pub critical: f64, pub best_days: f64, pub worst_days: f64, pub impact: f64 }

#[derive(Clone, Debug)]
pub struct DeadlineOdds { pub uid: u32, pub name: String, pub deadline: NaiveDateTime, pub chance: f64 }

#[derive(Clone, Debug)]
pub struct Forecast {
    pub runs: usize,
    pub finishes: Vec<NaiveDateTime>,
    pub planned: NaiveDateTime,
    pub drivers: Vec<Driver>,
    pub deadlines: Vec<DeadlineOdds>,
    pub with_range: usize,
    pub open_tasks: usize,
}

impl Forecast {
    pub fn percentile(&self, pct: f64) -> NaiveDateTime {
        if self.finishes.is_empty() { return self.planned; }
        let k = ((pct / 100.0) * self.finishes.len() as f64).ceil() as usize;
        self.finishes[k.clamp(1, self.finishes.len()) - 1]
    }
    pub fn chance_by(&self, at: NaiveDateTime) -> f64 {
        if self.finishes.is_empty() { return 1.0; }
        self.finishes.partition_point(|f| *f <= at) as f64 / self.finishes.len() as f64
    }
    pub fn chance_on_plan(&self) -> f64 { self.chance_by(self.planned) }
}

pub fn run(p: &Project, runs: usize, spread: Spread, mut progress: impl FnMut(f64) -> bool) -> Forecast {
    let mut base = p.clone();
    base.schedule();
    let planned = base.finish_date();
    let (lo, hi) = spread.factors();
    let (mut vary, mut with_range, mut open_tasks) = (vec![], 0, 0);
    for (i, t) in base.tasks.iter().enumerate() {
        if t.summary || t.percent >= 100 || t.is_milestone() || t.mode == TaskMode::Manual { continue; }
        open_tasks += 1;
        let (b, l, w) = match range_of(&base, i) {
            Some(r) => { with_range += 1; (r.0 as f64, r.1 as f64, r.2 as f64) }
            None => { let d = t.duration as f64; (d * lo, d, d * hi) }
        };
        if w - b > 0.5 { vary.push((i, b, l, w)); }
    }
    let dl_tasks: Vec<usize> = (0..base.tasks.len()).filter(|&i| base.tasks[i].deadline.is_some()).collect();
    let seed = base.tasks.iter().fold(0x5EED_u64, |h, t| h.wrapping_mul(31).wrapping_add(t.uid as u64 ^ t.duration as u64));
    let (mut rng, mut finishes) = (Rng(seed), Vec::with_capacity(runs));
    let (mut crit, mut met) = (vec![0usize; base.tasks.len()], vec![0usize; base.tasks.len()]);
    let (mut acc, mut sy, mut syy) = (vec![[0.0f64; 3]; vary.len()], 0.0f64, 0.0f64);
    let (mut sim, mut done) = (base.clone(), 0);
    for r in 0..runs {
        if r % 50 == 0 && !progress(r as f64 / runs as f64) { break; }
        let mut lens = Vec::with_capacity(vary.len());
        for &(i, b, l, w) in &vary {
            let left = 1.0 - base.tasks[i].percent as f64 / 100.0;
            let d = (l * (1.0 - left) + rng.triangular(b * left, l * left, w * left)).round().max(1.0) as i64;
            sim.tasks[i].duration = d;
            lens.push(d as f64);
        }
        sim.schedule();
        let f = sim.finish_date();
        let y = (f - planned).num_minutes() as f64 / 1440.0;
        sy += y;
        syy += y * y;
        for (k, &x) in lens.iter().enumerate() { acc[k][0] += x; acc[k][1] += x * x; acc[k][2] += x * y; }
        for (i, t) in sim.tasks.iter().enumerate() { if t.critical && !t.summary { crit[i] += 1; } }
        for &i in &dl_tasks { if !sim.tasks[i].deadline_missed() { met[i] += 1; } }
        finishes.push(f);
        done += 1;
    }
    progress(1.0);
    finishes.sort();
    let (n, mpd) = (done.max(1) as f64, base.minutes_per_day.max(1) as f64);
    let vy = syy / n - (sy / n).powi(2);
    let mut drivers: Vec<Driver> = vary.iter().enumerate().map(|(k, &(i, b, _, w))| {
        let [sx, sxx, sxy] = acc[k];
        let (cov, vx) = (sxy / n - (sx / n) * (sy / n), sxx / n - (sx / n).powi(2));
        let corr = if vx > 1e-9 && vy > 1e-9 { cov / (vx.sqrt() * vy.sqrt()) } else { 0.0 };
        Driver { uid: base.tasks[i].uid, name: base.tasks[i].name.clone(), critical: crit[i] as f64 / n, best_days: b / mpd, worst_days: w / mpd, impact: corr.max(0.0) }
    }).filter(|d| d.critical > 0.02 && d.impact > 0.02).collect();
    drivers.sort_by(|a, b| b.impact.partial_cmp(&a.impact).unwrap_or(std::cmp::Ordering::Equal));
    drivers.truncate(8);
    let deadlines = dl_tasks.iter().map(|&i| DeadlineOdds {
        uid: base.tasks[i].uid, name: base.tasks[i].name.clone(), deadline: base.tasks[i].deadline.unwrap_or(planned), chance: met[i] as f64 / n,
    }).collect();
    Forecast { runs: done, finishes, planned, drivers, deadlines, with_range, open_tasks }
}

pub fn odds_words(p: f64) -> String {
    match (p * 100.0).round() as i64 {
        0 => "almost no chance".into(),
        100 => "almost certain".into(),
        pct => format!("{pct}% chance"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn exact_plans_finish_on_the_planned_date() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        for t in &mut p.tasks { t.percent = 0; t.actual_start = None; t.actual_finish = None; }
        p.schedule();
        let f = run(&p, 50, Spread::Exact, |_| true);
        assert_eq!(f.runs, 50);
        assert_eq!(f.percentile(50.0), f.planned);
        assert!((f.chance_on_plan() - 1.0).abs() < 1e-9);
    }
}
