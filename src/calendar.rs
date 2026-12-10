//! Working-time calendars (Microsoft Project model) and resolved `Cal` date arithmetic.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Periods = Vec<(u16, u16)>;

const SEARCH_DAYS: i64 = 11_000;
const MAX_WORK: i64 = 200 * 366 * 1440;

pub fn standard_day() -> Periods { vec![(480, 720), (780, 1020)] }

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Hash)]
pub struct CalException {
    #[serde(default)]
    pub name: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
    #[serde(default)]
    pub periods: Periods,
}

impl CalException { pub fn working(&self) -> bool { !self.periods.is_empty() } }

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Hash)]
pub struct WorkCalendar {
    pub uid: u32,
    pub name: String,
    #[serde(default)]
    pub base: Option<u32>,
    pub week: [Option<Periods>; 7],
    #[serde(default)]
    pub exceptions: Vec<CalException>,
}

impl WorkCalendar {
    pub fn standard(uid: u32) -> Self {
        let week = std::array::from_fn(|d| Some(if d == 0 || d == 6 { vec![] } else { standard_day() }));
        Self { uid, name: "Standard".into(), base: None, week, exceptions: vec![] }
    }
    pub fn derived(uid: u32, name: &str, base: u32) -> Self {
        Self { uid, name: name.into(), base: Some(base), week: Default::default(), exceptions: vec![] }
    }
    pub fn is_base(&self) -> bool { self.base.is_none() }
    pub fn fill_base_defaults(&mut self) {
        if self.base.is_none() {
            let std = Self::standard(0);
            for d in 0..7 { if self.week[d].is_none() { self.week[d] = std.week[d].clone(); } }
        }
    }
}

pub fn normalize(p: &mut Periods) {
    p.retain(|(a, b)| b > a);
    p.sort();
    let mut out: Periods = Vec::with_capacity(p.len());
    for &(a, b) in p.iter() {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    *p = out;
}

fn intersect(a: &Periods, b: &Periods) -> Periods {
    let mut out = vec![];
    for &(a0, a1) in a {
        for &(b0, b1) in b {
            let (s, e) = (a0.max(b0), a1.min(b1));
            if e > s { out.push((s, e)); }
        }
    }
    normalize(&mut out);
    out
}

pub fn fmt_periods(p: &Periods) -> String {
    if p.is_empty() { return "Nonworking".into(); }
    p.iter().map(|&(a, b)| format!("{:02}:{:02}–{:02}:{:02}", a / 60, a % 60, b / 60, b % 60)).collect::<Vec<_>>().join(", ")
}

pub fn parse_periods(s: &str) -> Option<Periods> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("nonworking") || s.eq_ignore_ascii_case("off") { return Some(vec![]); }
    let time = |x: &str| -> Option<u16> {
        let x = x.trim();
        let (h, m) = match x.split_once(':') {
            Some((h, m)) => (h.trim().parse::<u16>().ok()?, m.trim().parse::<u16>().ok()?),
            None => (x.parse::<u16>().ok()?, 0),
        };
        (h <= 24 && m < 60 && h * 60 + m <= 1440).then(|| h * 60 + m)
    };
    let mut out = vec![];
    for part in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once(['-', '–']).or_else(|| part.split_once(" to "))?;
        let (a, b) = (time(a)?, time(b)?);
        if b <= a { return None; }
        out.push((a, b));
    }
    normalize(&mut out);
    Some(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cal {
    week: [Periods; 7],
    ex: BTreeMap<NaiveDate, Periods>,
    off: BTreeMap<NaiveDate, NaiveDate>,
}

fn off_runs(ex: &BTreeMap<NaiveDate, Periods>) -> BTreeMap<NaiveDate, NaiveDate> {
    let mut out = BTreeMap::new();
    let mut run: Option<(NaiveDate, NaiveDate)> = None;
    for (&d, p) in ex {
        if !p.is_empty() { continue; }
        run = match run {
            Some((a, b)) if b.succ_opt() == Some(d) => Some((a, d)),
            Some((a, b)) => { out.insert(a, b); Some((d, d)) }
            None => Some((d, d)),
        };
    }
    if let Some((a, b)) = run { out.insert(a, b); }
    out
}

fn split_start(dt: NaiveDateTime) -> (NaiveDate, u16) { (dt.date(), (dt.hour() * 60 + dt.minute()) as u16) }

fn split_end(dt: NaiveDateTime) -> (NaiveDate, u16) {
    let (d, m) = split_start(dt);
    if m == 0 { (d - Duration::days(1), 1440) } else { (d, m) }
}

pub fn at(d: NaiveDate, m: u16) -> NaiveDateTime {
    if m >= 1440 { (d + Duration::days(1)).and_time(NaiveTime::MIN) } else { d.and_hms_opt((m / 60) as u32, (m % 60) as u32, 0).unwrap() }
}

impl Cal {
    pub fn resolve(cals: &[WorkCalendar], uid: u32) -> Cal {
        let mut chain: Vec<&WorkCalendar> = vec![];
        let mut cur = cals.iter().find(|c| c.uid == uid);
        while let Some(c) = cur {
            if chain.iter().any(|x| x.uid == c.uid) { break; }
            chain.push(c);
            cur = c.base.and_then(|b| cals.iter().find(|x| x.uid == b));
        }
        let std = WorkCalendar::standard(0);
        let mut week: [Periods; 7] = std::array::from_fn(|d| {
            let mut p = chain.iter().find_map(|c| c.week[d].clone()).unwrap_or_else(|| std.week[d].clone().unwrap());
            normalize(&mut p);
            p
        });
        if week.iter().all(|p| p.is_empty()) {
            week = std::array::from_fn(|d| std.week[d].clone().unwrap());
        }
        let mut ex = BTreeMap::new();
        for c in chain.iter().rev() {
            for e in &c.exceptions {
                let mut p = e.periods.clone();
                normalize(&mut p);
                let to = e.to.min(e.from.checked_add_signed(Duration::days(366 * 60)).unwrap_or(NaiveDate::MAX));
                let mut d = e.from;
                while d <= to {
                    ex.insert(d, p.clone());
                    let Some(next) = d.succ_opt() else { break };
                    d = next;
                }
            }
        }
        let off = off_runs(&ex);
        Cal { week, ex, off }
    }

    pub fn intersect(&self, other: &Cal) -> Cal {
        let week: [Periods; 7] = std::array::from_fn(|d| intersect(&self.week[d], &other.week[d]));
        if week.iter().all(|p| p.is_empty()) { return self.clone(); }
        let ex: BTreeMap<_, _> = self.ex.keys().chain(other.ex.keys()).map(|&d| (d, intersect(self.periods(d), other.periods(d)))).collect();
        let off = off_runs(&ex);
        Cal { week, ex, off }
    }

    pub fn periods(&self, d: NaiveDate) -> &Periods { self.ex.get(&d).unwrap_or(&self.week[d.weekday().num_days_from_sunday() as usize]) }
    pub fn is_work_day(&self, d: NaiveDate) -> bool { !self.periods(d).is_empty() }
    pub fn day_minutes(&self, d: NaiveDate) -> i64 { self.periods(d).iter().map(|(a, b)| (b - a) as i64).sum() }
    pub fn day_start(&self, d: NaiveDate) -> NaiveDateTime { at(d, self.periods(d).first().map_or(480, |p| p.0)) }
    pub fn day_end(&self, d: NaiveDate) -> NaiveDateTime { at(d, self.periods(d).last().map_or(1020, |p| p.1)) }
    pub fn is_period_end(&self, dt: NaiveDateTime) -> bool { let (d, m) = split_end(dt); self.periods(d).iter().any(|p| p.1 == m) }

    fn off_run(&self, d: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
        let (&a, &b) = self.off.range(..=d).next_back()?;
        (b >= d).then_some((a, b))
    }
    fn step_day(&self, d: NaiveDate, fwd: bool) -> Option<NaiveDate> {
        let r = self.off_run(d);
        if fwd { r.map_or(d, |r| r.1).succ_opt() } else { r.map_or(d, |r| r.0).pred_opt() }
    }

    fn snap(&self, dt: NaiveDateTime, fwd: bool) -> NaiveDateTime {
        let (mut d, mut m) = if fwd { split_start(dt) } else { split_end(dt) };
        for _ in 0..SEARCH_DAYS {
            let ps = self.periods(d);
            if fwd {
                if let Some(&(a, _)) = ps.iter().find(|&&(_, b)| m < b) { return at(d, m.max(a)); }
            } else if let Some(&(_, b)) = ps.iter().rev().find(|&&(a, _)| m > a) {
                return at(d, m.min(b));
            }
            let Some(next) = self.step_day(d, fwd) else { break };
            (d, m) = (next, if fwd { 0 } else { 1440 });
        }
        dt
    }

    pub fn next_start(&self, dt: NaiveDateTime) -> NaiveDateTime { self.snap(dt, true) }
    pub fn prev_end(&self, dt: NaiveDateTime) -> NaiveDateTime { self.snap(dt, false) }

    fn shift(&self, dt: NaiveDateTime, w: i64, fwd: bool) -> NaiveDateTime {
        let w = w.clamp(-MAX_WORK, MAX_WORK);
        if w < 0 { return self.shift(dt, -w, !fwd); }
        if w == 0 { return dt; }
        let (mut d, mut m) = if fwd { split_start(dt) } else { split_end(dt) };
        let mut left = w;
        for _ in 0..SEARCH_DAYS * 2 {
            if fwd {
                for &(a, b) in self.periods(d) {
                    if b <= m { continue; }
                    let s = m.max(a);
                    let avail = (b - s) as i64;
                    if left <= avail { return at(d, s + left as u16); }
                    left -= avail;
                }
            } else {
                for &(a, b) in self.periods(d).iter().rev() {
                    if a >= m { continue; }
                    let e = m.min(b);
                    let avail = (e - a) as i64;
                    if left <= avail { return at(d, e - left as u16); }
                    left -= avail;
                }
            }
            let Some(next) = self.step_day(d, fwd) else { break };
            (d, m) = (next, if fwd { 0 } else { 1440 });
        }
        at(d, m)
    }

    pub fn add(&self, dt: NaiveDateTime, w: i64) -> NaiveDateTime { self.shift(dt, w, true) }
    pub fn sub(&self, dt: NaiveDateTime, w: i64) -> NaiveDateTime { self.shift(dt, w, false) }

    pub fn work_between(&self, a: NaiveDateTime, b: NaiveDateTime) -> i64 {
        if b < a { return -self.work_between(b, a); }
        let ((da, ma), (db, mb)) = (split_start(a), split_start(b));
        let (mut total, mut d, mut guard) = (0i64, da, 0);
        while d <= db && guard < SEARCH_DAYS * 4 {
            let (lo, hi) = (if d == da { ma } else { 0 }, if d == db { mb } else { 1440 });
            for &(p0, p1) in self.periods(d) {
                let (s, e) = (p0.max(lo), p1.min(hi));
                if e > s { total += (e - s) as i64; }
            }
            let Some(next) = self.step_day(d, true) else { break };
            d = next;
            guard += 1;
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime { NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, 0).unwrap() }

    #[test]
    fn standard_arithmetic() {
        let c = Cal::resolve(&[WorkCalendar::standard(1)], 1);
        assert_eq!(c.add(dt(2026, 12, 4, 8, 0), 480), dt(2026, 12, 4, 17, 0));
        assert_eq!(c.add(dt(2026, 12, 4, 8, 0), 960), dt(2026, 12, 7, 17, 0));
        assert_eq!(c.add(dt(2026, 12, 4, 8, 0), 240), dt(2026, 12, 4, 12, 0));
        assert_eq!(c.sub(dt(2026, 12, 7, 17, 0), 960), dt(2026, 12, 4, 8, 0));
        assert_eq!(c.sub(dt(2026, 12, 7, 8, 0), 60), dt(2026, 12, 4, 16, 0));
        assert_eq!(c.next_start(dt(2026, 12, 4, 17, 0)), dt(2026, 12, 7, 8, 0));
        assert_eq!(c.next_start(dt(2026, 12, 4, 12, 30)), dt(2026, 12, 4, 13, 0));
        assert_eq!(c.prev_end(dt(2026, 12, 7, 8, 0)), dt(2026, 12, 4, 17, 0));
        assert_eq!(c.work_between(dt(2026, 12, 4, 8, 0), dt(2026, 12, 7, 17, 0)), 960);
        assert_eq!(c.work_between(dt(2026, 12, 7, 17, 0), dt(2026, 12, 4, 8, 0)), -960);
    }

    #[test]
    fn an_exception_at_the_end_of_time_does_not_overflow() {
        let mut c = WorkCalendar::standard(1);
        c.exceptions.push(CalException { name: "x".into(), from: NaiveDate::MAX, to: NaiveDate::MAX, periods: vec![] });
        assert!(!Cal::resolve(&[c], 1).is_work_day(NaiveDate::MAX));
    }

    #[test]
    fn a_damaged_lag_does_not_recurse_forever() {
        let c = Cal::resolve(&[WorkCalendar::standard(1)], 1);
        let from = dt(2026, 12, 7, 8, 0);
        assert!(c.add(from, i64::MIN) < from && c.sub(from, i64::MIN) > from && c.add(from, i64::MAX) > from);
    }

    #[test]
    fn years_off_are_stepped_over() {
        let mut w = WorkCalendar::standard(1);
        let (from, to) = (NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(), NaiveDate::from_ymd_opt(2090, 12, 31).unwrap());
        w.exceptions.push(CalException { name: "Left".into(), from, to, periods: vec![] });
        let c = Cal::resolve(&[w], 1);
        let s = c.next_start(dt(2027, 3, 1, 8, 0));
        assert!(s.date() > from && c.is_work_day(s.date()), "{s}");
        let f = c.add(dt(2026, 12, 31, 8, 0), 960);
        assert!(f.date() > from && c.work_between(dt(2026, 12, 31, 8, 0), f) == 960);
        assert_eq!(c.sub(f, 960), dt(2026, 12, 31, 8, 0));
        assert_eq!(c.prev_end(s), dt(2026, 12, 31, 17, 0));
    }
}
