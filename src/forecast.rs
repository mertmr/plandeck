//! Odds of finishing on time: a Monte Carlo forecast of the plan.
//!
//! Each task can have a best case and a worst case besides its planned duration. The plan is
//! scheduled thousands of times with every unfinished task taking a random length in its range
//! (a triangular spread around the planned length), and the finish dates are counted. That
//! gives "80% chance to be done by 14 March", the chance of meeting each deadline, and which
//! tasks drive the risk.
//!
//! The ranges are kept in two Number custom fields named "Best case (days)" and
//! "Worst case (days)", so they travel with the .mpp file and show up as ordinary columns in
//! Microsoft Project.

use crate::model::*;
use chrono::NaiveDateTime;

/// How many times the plan is run, everywhere a forecast is shown (so the numbers agree).
pub const RUNS: usize = 2000;

pub const BEST_NAME: &str = "Best case (days)";
pub const WORST_NAME: &str = "Worst case (days)";

/// How uncertain tasks without their own range are.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Spread {
    /// They take exactly as long as planned.
    Exact,
    /// From 10% shorter to 30% longer.
    #[default]
    Some,
    /// From 20% shorter to 80% longer.
    Lots,
}

impl Spread {
    pub fn label(self) -> &'static str {
        match self {
            Spread::Exact => "Exactly as planned",
            Spread::Some => "A little (−10% to +30%)",
            Spread::Lots => "A lot (−20% to +80%)",
        }
    }
    fn factors(self) -> (f64, f64) {
        match self {
            Spread::Exact => (1.0, 1.0),
            Spread::Some => (0.9, 1.3),
            Spread::Lots => (0.8, 1.8),
        }
    }
}

/// Index of a custom field by its column name (any case), also accepting "Optimistic" and
/// "Pessimistic" names people use for the same thing.
fn field_index(p: &Project, names: &[&str]) -> Option<usize> {
    p.custom_fields
        .iter()
        .position(|c| c.numeric && names.iter().any(|n| c.name.trim().eq_ignore_ascii_case(n)))
}

fn best_index(p: &Project) -> Option<usize> {
    field_index(
        p,
        &[BEST_NAME, "Best case", "Optimistic", "Optimistic (days)"],
    )
}

fn worst_index(p: &Project) -> Option<usize> {
    field_index(
        p,
        &[
            WORST_NAME,
            "Worst case",
            "Pessimistic",
            "Pessimistic (days)",
        ],
    )
}

/// Field ids of Microsoft Project's Number1–Number20 task fields (low 16 bits).
fn number_field_ids() -> impl Iterator<Item = u16> {
    (87u16..=91).chain(302..=316)
}

/// Make sure the plan has the two range columns; returns their indexes (best, worst).
/// Uses the first Number fields the plan doesn't use yet.
pub fn ensure_fields(p: &mut Project) -> Result<(usize, usize), String> {
    let make = |p: &mut Project, name: &str| -> Result<usize, String> {
        let used: Vec<u32> = p.custom_fields.iter().map(|c| c.field_id).collect();
        let id = number_field_ids()
            .find(|id| !used.contains(&(0x0B40_0000 + *id as u32)))
            .ok_or("All 20 Number fields are already used")?;
        let field = task_field_name(id).unwrap_or_else(|| format!("Number{id}"));
        p.custom_fields.push(CustomField {
            name: name.into(),
            field,
            field_id: 0x0B40_0000 + id as u32,
            numeric: true,
        });
        Ok(p.custom_fields.len() - 1)
    };
    let b = match best_index(p) {
        Some(k) => k,
        None => make(p, BEST_NAME)?,
    };
    let w = match worst_index(p) {
        Some(k) => k,
        None => make(p, WORST_NAME)?,
    };
    Ok((b, w))
}

/// A task's range in working minutes (best, likely, worst), if it has one.
pub fn range_of(p: &Project, i: usize) -> Option<(i64, i64, i64)> {
    let mpd = p.minutes_per_day as f64;
    let num = |k: Option<usize>| {
        k.and_then(|k| {
            p.custom_value(i, k)
                .trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
        })
        .map(|d| (d * mpd).round() as i64)
    };
    let (b, w) = (num(best_index(p)), num(worst_index(p)));
    if b.is_none() && w.is_none() {
        return None;
    }
    let likely = p.tasks[i].duration;
    let best = b.unwrap_or(likely).min(likely).max(0);
    let worst = w.unwrap_or(likely).max(likely);
    Some((best, likely, worst))
}

/// Set a task's range in days (None clears that end).
#[cfg(test)]
pub fn set_range(
    p: &mut Project,
    i: usize,
    best_days: Option<f64>,
    worst_days: Option<f64>,
) -> Result<(), String> {
    let (b, w) = ensure_fields(p)?;
    p.set_custom_value(i, b, best_days.map(fmt_custom_number).unwrap_or_default());
    p.set_custom_value(i, w, worst_days.map(fmt_custom_number).unwrap_or_default());
    Ok(())
}

/// Small, fast random numbers (SplitMix64); seeded so the same plan gives the same forecast.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
    /// A triangular sample between a and c with its peak at b.
    fn triangular(&mut self, a: f64, b: f64, c: f64) -> f64 {
        if c - a < 1e-9 {
            return b;
        }
        let u = self.next();
        let f = (b - a) / (c - a);
        if u < f {
            a + ((c - a) * (b - a) * u).sqrt()
        } else {
            c - ((c - a) * (c - b) * (1.0 - u)).sqrt()
        }
    }
}

#[derive(Clone, Debug)]
pub struct Driver {
    pub uid: u32,
    pub name: String,
    /// Share of runs in which the task was on the critical path.
    pub critical: f64,
    /// Its range in days (best, worst).
    pub best_days: f64,
    pub worst_days: f64,
    /// How much it moves the finish: correlation of its length with the finish date.
    pub impact: f64,
}

#[derive(Clone, Debug)]
pub struct DeadlineOdds {
    pub uid: u32,
    pub name: String,
    pub deadline: NaiveDateTime,
    pub chance: f64,
}

#[derive(Clone, Debug)]
pub struct Forecast {
    pub runs: usize,
    /// Finish dates of all runs, earliest first.
    pub finishes: Vec<NaiveDateTime>,
    /// The finish with every task as planned.
    pub planned: NaiveDateTime,
    pub drivers: Vec<Driver>,
    pub deadlines: Vec<DeadlineOdds>,
    /// Tasks that have their own range.
    pub with_range: usize,
    pub open_tasks: usize,
}

impl Forecast {
    /// The date by which `pct` percent of runs were done.
    pub fn percentile(&self, pct: f64) -> NaiveDateTime {
        if self.finishes.is_empty() {
            return self.planned;
        }
        let k = ((pct / 100.0) * self.finishes.len() as f64).ceil() as usize;
        self.finishes[k.clamp(1, self.finishes.len()) - 1]
    }
    /// Chance (0–1) of being done by the end of `at`.
    pub fn chance_by(&self, at: NaiveDateTime) -> f64 {
        if self.finishes.is_empty() {
            return 1.0;
        }
        self.finishes.partition_point(|f| *f <= at) as f64 / self.finishes.len() as f64
    }
    /// Chance of finishing on the planned date or earlier.
    pub fn chance_on_plan(&self) -> f64 {
        self.chance_by(self.planned)
    }
}

/// Run the forecast. `progress` is called now and then with the share done (0–1); returning
/// false from it stops early.
pub fn run(
    p: &Project,
    runs: usize,
    spread: Spread,
    mut progress: impl FnMut(f64) -> bool,
) -> Forecast {
    let mut base = p.clone();
    base.schedule();
    let planned = base.finish_date();
    let (lo, hi) = spread.factors();
    // the tasks that vary: (index, best, likely, worst) in minutes of what's left
    let mut vary: Vec<(usize, f64, f64, f64)> = vec![];
    let mut with_range = 0;
    let mut open_tasks = 0;
    for (i, t) in base.tasks.iter().enumerate() {
        if t.summary || t.percent >= 100 || t.is_milestone() || t.mode == TaskMode::Manual {
            continue;
        }
        open_tasks += 1;
        let (b, l, w) = match range_of(&base, i) {
            Some(r) => {
                with_range += 1;
                (r.0 as f64, r.1 as f64, r.2 as f64)
            }
            None => {
                let d = t.duration as f64;
                (d * lo, d, d * hi)
            }
        };
        if w - b > 0.5 {
            vary.push((i, b, l, w));
        }
    }
    let leaves_with_deadline: Vec<usize> = (0..base.tasks.len())
        .filter(|&i| base.tasks[i].deadline.is_some())
        .collect();
    let seed = base.tasks.iter().fold(0x5EED_u64, |h, t| {
        h.wrapping_mul(31)
            .wrapping_add(t.uid as u64 ^ t.duration as u64)
    });
    let mut rng = Rng(seed);
    let mut finishes = Vec::with_capacity(runs);
    let mut crit = vec![0usize; base.tasks.len()];
    let mut met = vec![0usize; base.tasks.len()];
    // for the impact of each varying task: sums for a correlation with the finish
    let mut sx = vec![0.0f64; vary.len()];
    let mut sxx = vec![0.0f64; vary.len()];
    let mut sxy = vec![0.0f64; vary.len()];
    let (mut sy, mut syy) = (0.0f64, 0.0f64);
    let mut sim = base.clone();
    let mut done = 0;
    for r in 0..runs {
        if r % 50 == 0 && !progress(r as f64 / runs as f64) {
            break;
        }
        let mut lens = Vec::with_capacity(vary.len());
        for &(i, b, l, w) in &vary {
            let t = &base.tasks[i];
            // only what's left varies
            let left = 1.0 - t.percent as f64 / 100.0;
            let done_part = l * (1.0 - left);
            let x = rng.triangular(b * left, l * left, w * left);
            let d = (done_part + x).round().max(1.0) as i64;
            sim.tasks[i].duration = d;
            lens.push(d as f64);
        }
        sim.schedule();
        let f = sim.finish_date();
        let y = diff_days(planned, f);
        sy += y;
        syy += y * y;
        for (k, x) in lens.iter().enumerate() {
            sx[k] += x;
            sxx[k] += x * x;
            sxy[k] += x * y;
        }
        for (i, t) in sim.tasks.iter().enumerate() {
            if t.critical && !t.summary {
                crit[i] += 1;
            }
        }
        for &i in &leaves_with_deadline {
            if !sim.tasks[i].deadline_missed() {
                met[i] += 1;
            }
        }
        finishes.push(f);
        done += 1;
    }
    progress(1.0);
    finishes.sort();
    let n = done.max(1) as f64;
    let mpd = base.minutes_per_day.max(1) as f64;
    let mut drivers: Vec<Driver> = vary
        .iter()
        .enumerate()
        .map(|(k, &(i, b, _, w))| {
            let cov = sxy[k] / n - (sx[k] / n) * (sy / n);
            let vx = sxx[k] / n - (sx[k] / n).powi(2);
            let vy = syy / n - (sy / n).powi(2);
            let corr = if vx > 1e-9 && vy > 1e-9 {
                cov / (vx.sqrt() * vy.sqrt())
            } else {
                0.0
            };
            Driver {
                uid: base.tasks[i].uid,
                name: base.tasks[i].name.clone(),
                critical: crit[i] as f64 / n,
                best_days: b / mpd,
                worst_days: w / mpd,
                impact: corr.max(0.0),
            }
        })
        .filter(|d| d.critical > 0.02 && d.impact > 0.02)
        .collect();
    drivers.sort_by(|a, b| {
        b.impact
            .partial_cmp(&a.impact)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    drivers.truncate(8);
    let deadlines = leaves_with_deadline
        .iter()
        .map(|&i| DeadlineOdds {
            uid: base.tasks[i].uid,
            name: base.tasks[i].name.clone(),
            deadline: base.tasks[i].deadline.unwrap_or(planned),
            chance: met[i] as f64 / n,
        })
        .collect();
    Forecast {
        runs: done,
        finishes,
        planned,
        drivers,
        deadlines,
        with_range,
        open_tasks,
    }
}

/// Calendar days from a to b (fractional).
fn diff_days(a: NaiveDateTime, b: NaiveDateTime) -> f64 {
    (b - a).num_minutes() as f64 / 1440.0
}

/// "1 in 3", "9 in 10" style odds for a share.
pub fn odds_words(p: f64) -> String {
    let pct = (p * 100.0).round() as i64;
    match pct {
        0 => "almost no chance".into(),
        100 => "almost certain".into(),
        _ => format!("{pct}% chance"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn plan() -> Project {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        for t in p.tasks.iter_mut() {
            t.percent = 0;
            t.actual_start = None;
            t.actual_finish = None;
        }
        p.schedule();
        p
    }

    #[test]
    fn exact_plans_finish_on_the_planned_date() {
        let p = plan();
        let f = run(&p, 50, Spread::Exact, |_| true);
        assert_eq!(f.runs, 50);
        assert_eq!(f.percentile(50.0), f.planned);
        assert!((f.chance_on_plan() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn uncertainty_pushes_the_likely_finish_later() {
        let p = plan();
        let f = run(&p, 400, Spread::Lots, |_| true);
        assert!(
            f.percentile(80.0) > f.planned,
            "{} vs {}",
            f.percentile(80.0),
            f.planned
        );
        assert!(f.percentile(95.0) >= f.percentile(50.0));
        assert!(f.chance_on_plan() < 0.6);
        assert!(!f.drivers.is_empty());
        // the same plan gives the same forecast
        let g = run(&p, 400, Spread::Lots, |_| true);
        assert_eq!(f.finishes, g.finishes);
    }

    #[test]
    fn ranges_are_kept_in_number_fields_that_round_trip() {
        let mut p = plan();
        let i = (0..p.tasks.len())
            .find(|&i| !p.tasks[i].summary && p.tasks[i].duration > 0)
            .unwrap();
        set_range(&mut p, i, Some(1.0), Some(9.0)).unwrap();
        let (b, w) = ensure_fields(&mut p).unwrap();
        assert_eq!(p.custom_fields[b].name, BEST_NAME);
        assert!(p.custom_fields[b].field.starts_with("Number") && p.custom_fields[w].numeric);
        assert_eq!(p.custom_fields.len(), 2);
        let r = range_of(&p, i).unwrap();
        assert_eq!(r.0, p.minutes_per_day);
        assert_eq!(r.2, 9 * p.minutes_per_day);
        // through Project XML and back
        let xml = crate::xmlio::write_mspdi(&p);
        let back = crate::xmlio::read_mspdi(&xml, "t").unwrap();
        assert_eq!(range_of(&back, i).map(|r| (r.0, r.2)), Some((r.0, r.2)));
        // the wide task now drives the risk
        let f = run(&p, 300, Spread::Exact, |_| true);
        assert_eq!(f.with_range, 1);
        if p.tasks[i].critical {
            assert_eq!(f.drivers.first().map(|d| d.uid), Some(p.tasks[i].uid));
        }
    }
}
