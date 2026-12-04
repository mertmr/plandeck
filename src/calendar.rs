//! Working-time calendars as Microsoft Project defines them: base calendars with a work week
//! (working periods per weekday) and exceptions, and calendars derived from a base calendar
//! (resource calendars and the like) that inherit whatever they don't set themselves.
//!
//! `Cal` is a resolved calendar (base chain flattened) with the date arithmetic the scheduler
//! needs: moving to the next working moment, adding or removing working minutes and measuring
//! the working time between two moments.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Working periods of one day as minutes from midnight, `[from, to)`; `to` may be 1440.
pub type Periods = Vec<(u16, u16)>;

/// How far the date arithmetic looks for working time before giving up (about 30 years).
const SEARCH_DAYS: i64 = 11_000;

pub fn standard_day() -> Periods {
    vec![(480, 720), (780, 1020)]
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct CalException {
    #[serde(default)]
    pub name: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Working periods on these days; empty means the days are off.
    #[serde(default)]
    pub periods: Periods,
}

impl CalException {
    pub fn working(&self) -> bool {
        !self.periods.is_empty()
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct WorkCalendar {
    pub uid: u32,
    pub name: String,
    /// The calendar this one is based on. `None` for a base calendar.
    #[serde(default)]
    pub base: Option<u32>,
    /// Sunday to Saturday. `None` means "same as the base calendar" (a base calendar uses the
    /// standard week for days it leaves unset).
    pub week: [Option<Periods>; 7],
    #[serde(default)]
    pub exceptions: Vec<CalException>,
}

impl WorkCalendar {
    /// Microsoft Project's "Standard" calendar: Monday to Friday, 8:00–12:00 and 13:00–17:00.
    pub fn standard(uid: u32) -> WorkCalendar {
        let mut week: [Option<Periods>; 7] = Default::default();
        for (d, w) in week.iter_mut().enumerate() {
            *w = Some(if d == 0 || d == 6 { vec![] } else { standard_day() });
        }
        WorkCalendar { uid, name: "Standard".into(), base: None, week, exceptions: vec![] }
    }
    /// A calendar that takes everything from `base` (e.g. a new resource calendar).
    pub fn derived(uid: u32, name: &str, base: u32) -> WorkCalendar {
        WorkCalendar { uid, name: name.into(), base: Some(base), week: Default::default(), exceptions: vec![] }
    }
    pub fn is_base(&self) -> bool {
        self.base.is_none()
    }
}

/// Merge overlapping or touching periods and drop empty ones.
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
            if e > s {
                out.push((s, e));
            }
        }
    }
    normalize(&mut out);
    out
}

pub fn fmt_periods(p: &Periods) -> String {
    if p.is_empty() {
        return "Nonworking".into();
    }
    let t = |m: u16| format!("{:02}:{:02}", m / 60, m % 60);
    p.iter().map(|&(a, b)| format!("{}–{}", t(a), t(b))).collect::<Vec<_>>().join(", ")
}

/// "8:00-12:00, 13:00-17:00" (also "08:00 - 12:00; 13-17"). Empty text or "nonworking" = no work.
pub fn parse_periods(s: &str) -> Option<Periods> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("nonworking") || s.eq_ignore_ascii_case("off") {
        return Some(vec![]);
    }
    let time = |x: &str| -> Option<u16> {
        let x = x.trim();
        let (h, m) = match x.split_once(':') {
            Some((h, m)) => (h.trim().parse::<u16>().ok()?, m.trim().parse::<u16>().ok()?),
            None => (x.parse::<u16>().ok()?, 0),
        };
        (h <= 24 && m < 60 && h * 60 + m <= 1440).then_some(h * 60 + m)
    };
    let mut out = vec![];
    for part in s.split([',', ';']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (a, b) = part.split_once(['-', '–']).or_else(|| part.split_once(" to "))?;
        let (a, b) = (time(a)?, time(b)?);
        if b <= a {
            return None;
        }
        out.push((a, b));
    }
    normalize(&mut out);
    Some(out)
}

/// A resolved calendar: a full work week and the dates that differ from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cal {
    week: [Periods; 7],
    ex: BTreeMap<NaiveDate, Periods>,
}

fn split_start(dt: NaiveDateTime) -> (NaiveDate, u16) {
    (dt.date(), (dt.hour() * 60 + dt.minute()) as u16)
}

/// Like `split_start`, but midnight counts as the end of the previous day.
fn split_end(dt: NaiveDateTime) -> (NaiveDate, u16) {
    let (d, m) = split_start(dt);
    if m == 0 {
        (d - Duration::days(1), 1440)
    } else {
        (d, m)
    }
}

pub fn at(d: NaiveDate, m: u16) -> NaiveDateTime {
    if m >= 1440 {
        (d + Duration::days(1)).and_time(NaiveTime::MIN)
    } else {
        d.and_hms_opt((m / 60) as u32, (m % 60) as u32, 0).unwrap()
    }
}

impl Cal {
    /// The calendar `uid` with its base calendars applied; the standard calendar if it is unknown.
    pub fn resolve(cals: &[WorkCalendar], uid: u32) -> Cal {
        let mut chain: Vec<&WorkCalendar> = vec![];
        let mut cur = cals.iter().find(|c| c.uid == uid);
        while let Some(c) = cur {
            if chain.iter().any(|x| x.uid == c.uid) {
                break;
            }
            chain.push(c);
            cur = c.base.and_then(|b| cals.iter().find(|x| x.uid == b));
        }
        let std = WorkCalendar::standard(0);
        let mut week: [Periods; 7] = Default::default();
        for (d, w) in week.iter_mut().enumerate() {
            let mut p = chain.iter().find_map(|c| c.week[d].clone()).unwrap_or_else(|| std.week[d].clone().unwrap());
            normalize(&mut p);
            *w = p;
        }
        if week.iter().all(|p| p.is_empty()) {
            // a calendar without any working time can't schedule anything: use the standard week
            for (d, w) in week.iter_mut().enumerate() {
                *w = std.week[d].clone().unwrap();
            }
        }
        // exceptions of a derived calendar win over those of its base
        let mut ex = BTreeMap::new();
        for c in chain.iter().rev() {
            for e in &c.exceptions {
                let mut p = e.periods.clone();
                normalize(&mut p);
                let mut d = e.from;
                while d <= e.to {
                    ex.insert(d, p.clone());
                    d += Duration::days(1);
                }
            }
        }
        Cal { week, ex }
    }

    /// Working time common to both calendars (a task calendar together with a resource calendar).
    pub fn intersect(&self, other: &Cal) -> Cal {
        let mut week: [Periods; 7] = Default::default();
        for (d, w) in week.iter_mut().enumerate() {
            *w = intersect(&self.week[d], &other.week[d]);
        }
        let mut ex = BTreeMap::new();
        for d in self.ex.keys().chain(other.ex.keys()) {
            ex.insert(*d, intersect(self.periods(*d), other.periods(*d)));
        }
        if week.iter().all(|p| p.is_empty()) {
            return self.clone();
        }
        Cal { week, ex }
    }

    pub fn periods(&self, d: NaiveDate) -> &Periods {
        self.ex.get(&d).unwrap_or(&self.week[d.weekday().num_days_from_sunday() as usize])
    }
    pub fn is_work_day(&self, d: NaiveDate) -> bool {
        !self.periods(d).is_empty()
    }
    pub fn day_minutes(&self, d: NaiveDate) -> i64 {
        self.periods(d).iter().map(|(a, b)| (b - a) as i64).sum()
    }
    /// Start of the first working period of a day (or 8:00 on a day off).
    pub fn day_start(&self, d: NaiveDate) -> NaiveDateTime {
        at(d, self.periods(d).first().map(|p| p.0).unwrap_or(480))
    }
    /// End of the last working period of a day (or 17:00 on a day off).
    pub fn day_end(&self, d: NaiveDate) -> NaiveDateTime {
        at(d, self.periods(d).last().map(|p| p.1).unwrap_or(1020))
    }

    /// The first working moment at or after `dt`.
    pub fn next_start(&self, dt: NaiveDateTime) -> NaiveDateTime {
        let (mut d, mut m) = split_start(dt);
        for _ in 0..SEARCH_DAYS {
            for &(a, b) in self.periods(d) {
                if m < b {
                    return at(d, m.max(a));
                }
            }
            d += Duration::days(1);
            m = 0;
        }
        dt
    }

    /// The last working moment at or before `dt` (the end of a working period).
    pub fn prev_end(&self, dt: NaiveDateTime) -> NaiveDateTime {
        let (mut d, mut m) = split_end(dt);
        for _ in 0..SEARCH_DAYS {
            for &(a, b) in self.periods(d).iter().rev() {
                if m > a {
                    return at(d, m.min(b));
                }
            }
            d -= Duration::days(1);
            m = 1440;
        }
        dt
    }

    /// Whether `dt` lies at the end of a working period (e.g. 17:00 on a working day).
    pub fn is_period_end(&self, dt: NaiveDateTime) -> bool {
        let (d, m) = split_end(dt);
        self.periods(d).iter().any(|p| p.1 == m)
    }

    /// The moment `w` working minutes after `dt` (before it when negative). A result that falls
    /// on the end of a working period stays there rather than moving to the next one.
    pub fn add(&self, dt: NaiveDateTime, w: i64) -> NaiveDateTime {
        if w < 0 {
            return self.sub(dt, -w);
        }
        if w == 0 {
            return dt;
        }
        let (mut d, mut m) = split_start(dt);
        let mut left = w;
        for _ in 0..SEARCH_DAYS * 2 {
            for &(a, b) in self.periods(d) {
                if b <= m {
                    continue;
                }
                let s = m.max(a);
                let avail = (b - s) as i64;
                if left <= avail {
                    return at(d, s + left as u16);
                }
                left -= avail;
            }
            d += Duration::days(1);
            m = 0;
        }
        dt
    }

    /// The moment `w` working minutes before `dt`. A result on the start of a working period
    /// stays there.
    pub fn sub(&self, dt: NaiveDateTime, w: i64) -> NaiveDateTime {
        if w < 0 {
            return self.add(dt, -w);
        }
        if w == 0 {
            return dt;
        }
        let (mut d, mut m) = split_end(dt);
        let mut left = w;
        for _ in 0..SEARCH_DAYS * 2 {
            for &(a, b) in self.periods(d).iter().rev() {
                if a >= m {
                    continue;
                }
                let e = m.min(b);
                let avail = (e - a) as i64;
                if left <= avail {
                    return at(d, e - left as u16);
                }
                left -= avail;
            }
            d -= Duration::days(1);
            m = 1440;
        }
        dt
    }

    /// Working minutes from `a` to `b` (negative when `b` is earlier).
    pub fn work_between(&self, a: NaiveDateTime, b: NaiveDateTime) -> i64 {
        if b < a {
            return -self.work_between(b, a);
        }
        let (da, ma) = split_start(a);
        let (db, mb) = split_start(b);
        let mut total = 0i64;
        let mut d = da;
        let mut guard = 0;
        while d <= db && guard < SEARCH_DAYS * 4 {
            let lo = if d == da { ma } else { 0 };
            let hi = if d == db { mb } else { 1440 };
            for &(p0, p1) in self.periods(d) {
                let (s, e) = (p0.max(lo), p1.min(hi));
                if e > s {
                    total += (e - s) as i64;
                }
            }
            d += Duration::days(1);
            guard += 1;
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, 0).unwrap()
    }

    #[test]
    fn standard_arithmetic() {
        let c = Cal::resolve(&[WorkCalendar::standard(1)], 1);
        // Friday 2026-12-04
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
    fn derived_calendars_and_exceptions() {
        let mut base = WorkCalendar::standard(1);
        base.exceptions.push(CalException { name: "Holiday".into(), from: NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(), to: NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(), periods: vec![] });
        let mut night = WorkCalendar::derived(2, "Alex", 1);
        night.week[5] = Some(vec![(480, 720)]); // Friday mornings only
        night.exceptions.push(CalException { name: "Saturday shift".into(), from: NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(), to: NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(), periods: vec![(600, 1440)] });
        let cals = vec![base, night];
        let c = Cal::resolve(&cals, 2);
        assert_eq!(c.day_minutes(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap()), 240);
        assert_eq!(c.day_minutes(NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()), 840);
        assert!(!c.is_work_day(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()));
        // Friday 8:00 + 4h = 12:00, then Saturday 10:00..24:00, then Tuesday
        assert_eq!(c.add(dt(2026, 12, 4, 8, 0), 240 + 840), dt(2026, 12, 6, 0, 0));
        assert_eq!(c.add(dt(2026, 12, 4, 8, 0), 240 + 840 + 60), dt(2026, 12, 8, 9, 0));
        assert_eq!(c.sub(dt(2026, 12, 6, 0, 0), 840), dt(2026, 12, 5, 10, 0));
        let both = c.intersect(&Cal::resolve(&cals, 1));
        assert_eq!(both.day_minutes(NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()), 0);
    }

    #[test]
    fn period_text() {
        assert_eq!(parse_periods("8:00-12:00, 13-17"), Some(vec![(480, 720), (780, 1020)]));
        assert_eq!(parse_periods("22:00-24:00"), Some(vec![(1320, 1440)]));
        assert_eq!(parse_periods(""), Some(vec![]));
        assert_eq!(parse_periods("17-8"), None);
        assert_eq!(fmt_periods(&vec![(480, 720)]), "08:00–12:00");
    }
}
