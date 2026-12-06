//! Things that make PlanDeck easy to pick up without knowing project-management words:
//! the welcome screen, friendly dates, "why is this date here?" explanations (like Microsoft
//! Project's Task Inspector), plain-language problems with one-click fixes, typing a task as a
//! sentence, the pop-up date and duration pickers, celebrations, first-run tips and the
//! recovery copy of unsaved work.
//!
//! Nothing here adds data to the project: every change goes through ordinary Project fields
//! (names, durations, links, start dates, resources, % complete).

use crate::app::*;
use crate::icons::{draw as icon, Icon};
use crate::model::*;
use crate::modern::*;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Weekday};
use egui::*;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// Friendly dates
// ---------------------------------------------------------------------------

/// "Fri, Mar 14" (or "Mar 14, 2027" when it isn't this year).
pub fn friendly_date(d: NaiveDate, today: NaiveDate) -> String {
    if d.year() == today.year() {
        d.format("%a, %b %-d").to_string()
    } else {
        d.format("%b %-d, %Y").to_string()
    }
}

/// "today", "tomorrow", "in 3 days", "in 2 weeks", "5 days ago", …
pub fn relative_days(d: NaiveDate, today: NaiveDate) -> String {
    let n = (d - today).num_days();
    match n {
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        2..=13 => format!("in {n} days"),
        -13..=-2 => format!("{} days ago", -n),
        _ => {
            let a = n.abs();
            let (v, unit) = if a < 60 {
                ((a as f64 / 7.0).round() as i64, "week")
            } else if a < 730 {
                ((a as f64 / 30.4).round() as i64, "month")
            } else {
                ((a as f64 / 365.0).round() as i64, "year")
            };
            let u = if v == 1 { unit.to_string() } else { format!("{unit}s") };
            if n > 0 {
                format!("in {v} {u}")
            } else {
                format!("{v} {u} ago")
            }
        }
    }
}

/// A task name shortened for a button label.
pub fn short_name(s: &str) -> String {
    if s.chars().count() <= 22 {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(20).collect::<String>().trim_end())
    }
}

fn first_of_month(d: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap()
}

fn next_weekday(from: NaiveDate, wd: Weekday, allow_same: bool) -> NaiveDate {
    let mut d = if allow_same { from } else { from + Duration::days(1) };
    while d.weekday() != wd {
        d += Duration::days(1);
    }
    d
}

// ---------------------------------------------------------------------------
// Problems worth a look, with fixes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum Issue {
    /// A task that should be finished by now.
    Overdue(usize),
    /// A task that finishes after its deadline.
    Deadline(usize),
    /// A person with two tasks at the same time (task rows, the earlier first).
    Overbooked { who: String, a: usize, b: usize },
    /// Links that go round in a circle.
    Loop,
}

// ---------------------------------------------------------------------------
// Typing a task as a sentence
// ---------------------------------------------------------------------------

/// What was understood in a sentence like "Bake cake 2 days after Buy flour @Sam".
#[derive(Debug, Default, PartialEq)]
pub struct QuickAdd {
    pub name: String,
    pub duration: Option<i64>,
    pub start: Option<NaiveDate>,
    /// Rows of the tasks it comes after.
    pub after: Vec<usize>,
    pub people: Vec<String>,
}

impl QuickAdd {
    pub fn understood_anything(&self) -> bool {
        self.duration.is_some() || self.start.is_some() || !self.after.is_empty() || !self.people.is_empty()
    }
}

/// A known person by full name or (when unique) first name.
fn known_person(p: &Project, s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches(['.', '!', ',']);
    if s.is_empty() {
        return None;
    }
    if let Some(r) = p.resources.iter().find(|r| r.name.eq_ignore_ascii_case(s)) {
        return Some(r.name.clone());
    }
    let firsts: Vec<&Resource> = p.resources.iter().filter(|r| r.name.split_whitespace().next().is_some_and(|f| f.eq_ignore_ascii_case(s))).collect();
    if firsts.len() == 1 {
        return Some(firsts[0].name.clone());
    }
    None
}

/// A task by "#3" / "3" (row number) or by its name (exact, or an unambiguous start of it).
fn find_task(p: &Project, s: &str, skip: Option<usize>) -> Option<usize> {
    let s = s.trim().trim_end_matches(['.', '!', ',']).trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.trim_start_matches('#').parse::<usize>() {
        return (n >= 1 && n <= p.tasks.len() && Some(n - 1) != skip).then_some(n - 1);
    }
    let low = s.to_lowercase();
    let cands = |f: &dyn Fn(&str) -> bool| -> Vec<usize> { (0..p.tasks.len()).filter(|&i| Some(i) != skip && f(&p.tasks[i].name.to_lowercase())).collect() };
    let exact = cands(&|n| n == low);
    if let Some(&i) = exact.first() {
        return Some(i);
    }
    if low.chars().count() >= 3 {
        let pre = cands(&|n| n.starts_with(&low));
        if pre.len() == 1 {
            return Some(pre[0]);
        }
    }
    if low.chars().count() >= 4 {
        let has = cands(&|n| n.contains(&low));
        if has.len() == 1 {
            return Some(has[0]);
        }
    }
    None
}

const DUR_UNITS: [&str; 17] = ["day", "days", "d", "week", "weeks", "wk", "wks", "w", "hour", "hours", "hr", "hrs", "h", "month", "months", "mo", "mos"];

/// Parse a duration made of the last words of `words` ("2 days", "3d", "a week").
fn tail_duration(p: &Project, words: &[&str]) -> Option<(usize, i64)> {
    let n = words.len();
    let low = |w: &str| w.to_lowercase();
    // "3d", "2w", "4h"
    if n >= 1 {
        let w = low(words[n - 1]);
        let digits = w.trim_end_matches(|c: char| c.is_alphabetic());
        let unit = &w[digits.len()..];
        if !digits.is_empty() && digits.parse::<f64>().is_ok() && DUR_UNITS.contains(&unit) {
            if let Some(m) = p.parse_dur(&w) {
                return Some((1, m));
            }
        }
    }
    if n >= 2 {
        let (a, u) = (low(words[n - 2]), low(words[n - 1]));
        if DUR_UNITS.contains(&u.as_str()) {
            let num = match a.as_str() {
                "a" | "an" | "one" => Some("1".to_string()),
                "two" => Some("2".into()),
                "three" => Some("3".into()),
                "half" => Some("0.5".into()),
                _ if a.replace(',', ".").parse::<f64>().is_ok() => Some(a.replace(',', ".")),
                _ => None,
            };
            if let Some(num) = num {
                if let Some(m) = p.parse_dur(&format!("{num} {u}")) {
                    return Some((2, m));
                }
            }
        }
    }
    None
}

/// Read a sentence typed as a new task. Only phrases at the end of the text are read (and
/// "@name" anywhere), so ordinary task names are left alone: "Buy 2 days of food" stays a name,
/// "Bake cake 2 days after Buy flour @Sam" becomes "Bake cake", 2 days, after "Buy flour", Sam.
pub fn parse_quick_add(p: &Project, text: &str, today: NaiveDate, skip: Option<usize>) -> QuickAdd {
    let mut q = QuickAdd::default();
    let mut words: Vec<String> = vec![];
    let all: Vec<&str> = text.split_whitespace().collect();
    let mut k = 0;
    while k < all.len() {
        let w = all[k];
        k += 1;
        match w.strip_prefix('@') {
            Some(n) => {
                let clean = |s: &str| {
                    s.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'')
                        .to_string()
                };
                let n = clean(n);
                if n.is_empty() {
                    words.push(w.to_string());
                    continue;
                }
                // "@Serap Dinçer": the longest run of words that is someone's full name
                let mut best: Option<(usize, String)> = None;
                for extra in 1..=3.min(all.len() - k) {
                    let full = std::iter::once(n.clone())
                        .chain(all[k..k + extra].iter().map(|x| clean(x)))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if let Some(r) = p
                        .resources
                        .iter()
                        .find(|r| r.name.eq_ignore_ascii_case(&full))
                    {
                        best = Some((extra, r.name.clone()));
                    }
                }
                match best {
                    Some((extra, name)) => {
                        k += extra;
                        q.people.push(name);
                    }
                    None => q.people.push(known_person(p, &n).unwrap_or(n)),
                }
            }
            None => words.push(w.to_string()),
        }
    }
    let mut s = words.join(" ");
    for _ in 0..8 {
        s = s.trim().trim_end_matches([',', ';', '.']).trim().to_string();
        let lower = s.to_ascii_lowercase();
        // ", Sam" / " for Sam" / " with Sam" (people already in the project)
        let mut hit = false;
        for sep in [", ", " for ", " with ", " by "] {
            if let Some(pos) = lower.rfind(sep) {
                if let Some(name) = known_person(p, &s[pos + sep.len()..]) {
                    q.people.insert(0, name);
                    s.truncate(pos);
                    hit = true;
                    break;
                }
            }
        }
        if hit {
            continue;
        }
        // " after <task>" (also "after A and B")
        let mut search = lower.len();
        while let Some(pos) = lower[..search].rfind(" after ") {
            let rest = &s[pos + 7..];
            let found: Option<Vec<usize>> = find_task(p, rest, skip).map(|i| vec![i]).or_else(|| {
                let parts: Vec<Option<usize>> = rest.split(" and ").flat_map(|x| x.split(',')).map(|x| find_task(p, x, skip)).collect();
                (parts.len() > 1 && parts.iter().all(|x| x.is_some())).then(|| parts.into_iter().flatten().collect())
            });
            if let Some(rows) = found {
                for r in rows {
                    if !q.after.contains(&r) {
                        q.after.push(r);
                    }
                }
                s.truncate(pos);
                hit = true;
                break;
            }
            search = pos;
        }
        if hit {
            continue;
        }
        // when it starts
        if q.start.is_none() {
            let ws: Vec<&str> = s.split_whitespace().collect();
            let n = ws.len();
            let last = ws.last().map(|w| w.to_lowercase()).unwrap_or_default();
            let last2 = if n >= 2 { format!("{} {}", ws[n - 2], ws[n - 1]).to_lowercase() } else { String::new() };
            let weekday = |w: &str| -> Option<Weekday> {
                Some(match w {
                    "monday" | "mon" => Weekday::Mon,
                    "tuesday" | "tue" => Weekday::Tue,
                    "wednesday" | "wed" => Weekday::Wed,
                    "thursday" | "thu" => Weekday::Thu,
                    "friday" | "fri" => Weekday::Fri,
                    "saturday" | "sat" => Weekday::Sat,
                    "sunday" | "sun" => Weekday::Sun,
                    _ => return None,
                })
            };
            let mut found: Option<(usize, NaiveDate)> = None;
            if n >= 2 && last2 == "next week" {
                found = Some((2, next_weekday(today, Weekday::Mon, false)));
            } else if n >= 2 && (last == "today" || last == "tomorrow") {
                found = Some((1, if last == "today" { today } else { today + Duration::days(1) }));
                if ws[n - 2].eq_ignore_ascii_case("from") || ws[n - 2].eq_ignore_ascii_case("starting") {
                    found = found.map(|(k, d)| (k + 1, d));
                }
            } else if n >= 3 && ws[n - 2].eq_ignore_ascii_case("on") {
                if let Some(wd) = weekday(&last) {
                    found = Some((2, next_weekday(today, wd, true)));
                }
            }
            if found.is_none() {
                // "on Dec 7", "on 7 Dec", "on 2026-12-07"
                if let Some(pos) = lower.rfind(" on ") {
                    let cand = s[pos + 4..].trim().trim_end_matches(['.', ',']);
                    let with_year = format!("{cand} {}", today.year());
                    let d = parse_date(cand).or_else(|| parse_date(&with_year)).map(|d| {
                        if d < today - Duration::days(60) && cand.chars().filter(|c| c.is_ascii_digit()).count() < 4 {
                            d.with_year(d.year() + 1).unwrap_or(d)
                        } else {
                            d
                        }
                    });
                    if let Some(d) = d {
                        q.start = Some(d);
                        s.truncate(pos);
                        continue;
                    }
                }
            }
            if let Some((k, d)) = found {
                if n > k {
                    q.start = Some(d);
                    let keep: Vec<&str> = ws[..n - k].to_vec();
                    let keep = if keep.last().is_some_and(|w| w.eq_ignore_ascii_case("on") || w.eq_ignore_ascii_case("starting")) { &keep[..keep.len() - 1] } else { &keep[..] };
                    s = keep.join(" ");
                    continue;
                }
            }
        }
        // how long it takes
        if q.duration.is_none() {
            let ws: Vec<&str> = s.split_whitespace().collect();
            if let Some((k, m)) = tail_duration(p, &ws) {
                if ws.len() > k {
                    let mut keep = ws[..ws.len() - k].to_vec();
                    if keep.len() > 1 && keep.last().is_some_and(|w| ["for", "takes", "lasting"].contains(&w.to_lowercase().as_str())) {
                        keep.pop();
                    }
                    q.duration = Some(m);
                    s = keep.join(" ");
                    continue;
                }
            }
        }
        break;
    }
    q.name = s.trim().trim_end_matches([',', ';']).trim().to_string();
    if q.name.is_empty() {
        // everything looked like a phrase: keep what was typed as the name instead
        return QuickAdd { name: text.trim().to_string(), ..Default::default() };
    }
    q
}

// ---------------------------------------------------------------------------
// The calendar picker
// ---------------------------------------------------------------------------

/// A month calendar with quick choices; returns the day clicked. The shown month is kept under
/// `id` between frames.
pub fn date_picker_ui(ui: &mut Ui, id: Id, current: Option<NaiveDate>, today: NaiveDate, cal: Option<&Cal>) -> Option<NaiveDate> {
    let t = th();
    let mut month: NaiveDate = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| first_of_month(current.unwrap_or(today)));
    let mut picked = None;
    let cell = 34.0;
    let w = 7.0 * cell;
    ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
    // quick choices
    let quick = [
        ("Today", today),
        ("Tomorrow", today + Duration::days(1)),
        ("Next Monday", next_weekday(today, Weekday::Mon, false)),
        ("In a week", today + Duration::days(7)),
    ];
    for row in quick.chunks(2) {
        let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        let bw = (w - 6.0) / 2.0;
        for (k, (label, d)) in row.iter().enumerate() {
            let br = Rect::from_min_size(pos2(r.left() + k as f32 * (bw + 6.0), r.top()), vec2(bw, 30.0));
            let resp = ui.interact(br, id.with(("quick", *label)), Sense::click());
            let on = current == Some(*d);
            ui.painter().rect(br, 8.0, if on { t.accent_soft } else if resp.hovered() { t.hover } else { t.sunken }, Stroke::new(1.0, if on { t.accent } else { t.line }), StrokeKind::Inside);
            ui.painter().text(br.center(), Align2::CENTER_CENTER, *label, md(13.0), if on { t.accent_ink } else { t.ink });
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.on_hover_text(friendly_date(*d, today)).clicked() {
                picked = Some(*d);
            }
        }
    }
    // month header
    let (hr, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    ui.painter().text(hr.center(), Align2::CENTER_CENTER, month.format("%B %Y").to_string(), sb(14.0), t.ink);
    for (dir, x) in [(-1, hr.left() + 16.0), (1, hr.right() - 16.0)] {
        let br = Rect::from_center_size(pos2(x, hr.center().y), vec2(30.0, 30.0));
        let resp = ui.interact(br, id.with(("mon", dir)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(br, 8.0, t.hover);
        }
        let ic = if dir < 0 { Icon::ChevronLeft } else { Icon::ChevronRight };
        icon(ui.painter(), ic, br.center(), 14.0, t.ink2);
        if resp.clicked() {
            month = if dir < 0 { first_of_month(month - Duration::days(1)) } else { first_of_month(month + Duration::days(32)) };
        }
    }
    // weekday names
    let (wr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    for (k, n) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
        ui.painter().text(pos2(wr.left() + (k as f32 + 0.5) * cell, wr.center().y), Align2::CENTER_CENTER, *n, md(11.0), t.ink3);
    }
    // days
    let (gr, _) = ui.allocate_exact_size(vec2(w, 6.0 * (cell - 2.0)), Sense::hover());
    let first = week_start(month);
    for k in 0..42 {
        let day = first + Duration::days(k);
        let r = Rect::from_min_size(pos2(gr.left() + (k % 7) as f32 * cell, gr.top() + (k / 7) as f32 * (cell - 2.0)), vec2(cell, cell - 2.0)).shrink(2.0);
        let resp = ui.interact(r, id.with(("day", k)), Sense::click());
        let in_month = day.month() == month.month();
        let off = cal.is_some_and(|c| !c.is_work_day(day));
        let is_sel = current == Some(day);
        let p = ui.painter();
        if is_sel {
            p.rect_filled(r, 8.0, t.accent);
        } else if resp.hovered() {
            p.rect_filled(r, 8.0, t.hover);
        }
        if day == today && !is_sel {
            p.rect_stroke(r, 8.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
        }
        let col = if is_sel {
            t.on_accent
        } else if !in_month {
            mix(t.ink3, t.surface, 0.4)
        } else if off {
            t.ink3
        } else {
            t.ink
        };
        p.text(r.center(), Align2::CENTER_CENTER, day.day().to_string(), if is_sel || day == today { sb(13.0) } else { rg(13.0) }, col);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let tip = if off { format!("{} – a day off", friendly_date(day, today)) } else { friendly_date(day, today) };
        if resp.on_hover_text(tip).clicked() {
            picked = Some(day);
        }
    }
    ui.data_mut(|d| d.insert_temp(id, month));
    picked
}

/// A choice made in the pop-up helper under a cell being edited.
pub enum CellPick {
    Date(NaiveDate),
    Duration(i64),
}

// ---------------------------------------------------------------------------
// Confetti
// ---------------------------------------------------------------------------

pub struct Confetti {
    pub at: f64,
    pub origin: Pos2,
    pub big: bool,
}

fn hash01(k: u32, salt: u32) -> f32 {
    let mut h = k.wrapping_mul(2654435761) ^ salt.wrapping_mul(40503);
    h ^= h >> 13;
    h = h.wrapping_mul(1274126177);
    h ^= h >> 16;
    (h % 10000) as f32 / 10000.0
}

// ---------------------------------------------------------------------------
// First-run tips
// ---------------------------------------------------------------------------

/// (anchor, title, text)
pub const TIPS: [(&str, &str, &str); 4] = [
    ("new_task", "Add a task", "Click here to add a task, or just start typing. Press Enter to add the next one.\n\nTip: type a sentence like \"Bake cake 2 days after Buy flour @Sam\"."),
    ("nav_board", "Move cards around", "The Board shows your tasks as cards. Drag a card to \"In progress\" or \"Completed\"."),
    ("nav_timeline", "See it on a timeline", "Drag a bar to move it, drag its right end to make it longer, and drag the little dot at its end onto another bar to link them."),
    ("simple_toggle", "Need more tools?", "Turn Simple mode off to see every Microsoft Project tool. You can switch back any time."),
];

// ---------------------------------------------------------------------------
// Recovery copy of unsaved work
// ---------------------------------------------------------------------------

pub fn recovery_path() -> Option<PathBuf> {
    prefs_path().map(|p| p.with_file_name("recovery.plandeck"))
}

impl PlanApp {
    pub fn simple(&self) -> bool {
        self.prefs.simple
    }

    // ---- explanations ----

    /// Why task `i` has the dates it has, in plain words (like Project's Task Inspector).
    pub fn why_dates(&self, i: usize) -> Vec<String> {
        explain_dates(&self.proj, i, self.today)
    }
}

/// Why task `i` has the dates it has, in plain words.
/// Apply what was understood in a typed sentence to task `row`; returns what was done, in words.
pub fn apply_quick_add(
    proj: &mut Project,
    row: usize,
    q: &QuickAdd,
    today: NaiveDate,
) -> Option<String> {
    if !q.understood_anything() || row >= proj.tasks.len() {
        return None;
    }
    let mut said: Vec<String> = vec![];
    if let Some(d) = q.duration {
        proj.set_duration(row, d);
        said.push(proj.fmt_dur(d));
    }
    if let Some(day) = q.start {
        let dt = proj.task_calendar(&proj.tasks[row]).day_start(day);
        proj.set_start(row, dt);
        said.push(format!("starting {}", friendly_date(day, today)));
    }
    let su = proj.tasks[row].uid;
    let mut names = vec![];
    for &a in &q.after {
        let Some(pt) = proj.tasks.get(a) else {
            continue;
        };
        let pu = pt.uid;
        if pu == su
            || proj.tasks[row].preds.iter().any(|l| l.pred == pu)
            || proj.creates_cycle(pu, su)
        {
            continue;
        }
        names.push(format!("\"{}\"", pt.name));
        proj.tasks[row].preds.push(crate::model::Link {
            pred: pu,
            kind: LinkType::FS,
            lag: 0,
        });
    }
    if !names.is_empty() {
        said.push(format!("after {}", names.join(" and ")));
    }
    if !q.people.is_empty() {
        let mut all: Vec<String> = proj.tasks[row]
            .resource_uids()
            .filter_map(|u| proj.res_by_uid(u))
            .map(|r| r.name.clone())
            .collect();
        for n in &q.people {
            if !all.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                all.push(n.clone());
            }
        }
        proj.set_resource_names(row, &all.join(", "));
        said.push(format!("for {}", q.people.join(" and ")));
    }
    Some(said.join(", "))
}

pub fn explain_dates(p: &Project, i: usize, today: NaiveDate) -> Vec<String> {
        let Some(t) = p.tasks.get(i) else { return vec![] };
        let fd = |d: NaiveDateTime| friendly_date(d.date(), today);
        let mut out = vec![];
        if t.summary {
            out.push(format!("It's a group of tasks: it runs from the first one inside it ({}) to the last one ({}).", fd(t.start), fd(t.finish)));
            return out;
        }
        let constraint_rules = t.constraint.filter(|_| !matches!(t.constraint_kind(), ConstraintType::Asap | ConstraintType::Alap)).filter(|c| c.date() == t.start.date() || c.date() == t.finish.date());
        if let Some(a) = t.actual_start {
            out.push(format!("It really started on {}.", fd(a)));
        } else if t.mode == TaskMode::Manual {
            out.push(format!("You put it on {} yourself, so it stays there (scheduled manually).", fd(t.start)));
        } else if let (Some(c), ConstraintType::Snet) = (constraint_rules, t.constraint_kind()) {
            out.push(format!("You picked its start: not before {}.", fd(c)));
        } else if let Some(c) = constraint_rules {
            out.push(format!("It's pinned to a date: \"{}\" {}.", t.constraint_kind().label().to_lowercase(), fd(c)));
        } else if let Some(line) = driver_text(p, i, today) {
            out.push(line);
        } else if t.constraint_kind() == ConstraintType::Alap {
            out.push("It's set to start as late as it can without making the project end later.".into());
        } else {
            out.push(format!("Nothing has to happen before it, so it starts when the project starts ({}).", friendly_date(p.start, today)));
        }
        if t.is_milestone() {
            out.push("It's a milestone: a moment, so it takes no time.".into());
        } else {
            let span = (t.finish.date() - t.start.date()).num_days() + 1;
            let work_days = (t.duration as f64 / p.minutes_per_day.max(1) as f64).ceil() as i64;
            let note = if span > work_days.max(1) { " (weekends and days off don't count)" } else { "" };
            out.push(format!("It takes {}, so it ends on {}{note}.", p.fmt_dur(t.duration), fd(t.finish)));
        }
        if let Some(d) = t.deadline {
            if t.deadline_missed() {
                out.push(format!("That's after its deadline of {}!", fd(d)));
            } else {
                out.push(format!("Its deadline is {}.", fd(d)));
            }
        }
        if t.percent < 100 {
            if t.critical {
                out.push("If it's late, the whole project ends later.".into());
            } else if t.slack > 0 {
                out.push(format!("It can slip by {} without moving the end of the project.", p.fmt_dur(t.slack)));
            }
        }
        out
}

/// The link that decides the task's dates, described.
fn driver_text(p: &Project, i: usize, today: NaiveDate) -> Option<String> {
        let t = &p.tasks[i];
        let cal = p.task_calendar(t);
        let parents = p.parents();
        let mut chain = vec![i];
        let mut j = parents[i];
        while let Some(k) = j {
            chain.push(k);
            j = parents[k];
        }
        for &ci in &chain {
            for l in &p.tasks[ci].preds {
                let Some(pi) = p.index_of_uid(l.pred) else { continue };
                let pt = &p.tasks[pi];
                let anchor = match l.kind {
                    LinkType::FS | LinkType::FF => pt.finish,
                    LinkType::SS | LinkType::SF => pt.start,
                };
                let implied = cal.add(anchor, l.lag);
                let target = match l.kind {
                    LinkType::FS | LinkType::SS => if ci == i { t.start } else { p.tasks[ci].start },
                    LinkType::FF | LinkType::SF => if ci == i { t.finish } else { p.tasks[ci].finish },
                };
                if cal.work_between(implied, target).abs() > 1 {
                    continue;
                }
                let name = &pt.name;
                let when = friendly_date(anchor.date(), today);
                let lag = if l.lag > 0 {
                    format!(", and then waits {}", p.fmt_lag(l.lag).trim_start_matches('+'))
                } else if l.lag < 0 {
                    format!(", overlapping it by {}", p.fmt_lag(l.lag).trim_start_matches('-'))
                } else {
                    String::new()
                };
                let who = if ci == i { "It".to_string() } else { format!("Its group \"{}\"", p.tasks[ci].name) };
                return Some(match l.kind {
                    LinkType::FS => format!("{who} comes after \"{name}\", which finishes on {when}{lag}."),
                    LinkType::SS => format!("{who} starts when \"{name}\" starts ({when}){lag}."),
                    LinkType::FF => format!("{who} has to finish when \"{name}\" finishes ({when}){lag}."),
                    LinkType::SF => format!("{who} has to finish when \"{name}\" starts ({when}){lag}."),
                });
            }
        }
        None
}

impl PlanApp {
    // ---- problems ----

    pub fn issues(&self) -> Vec<Issue> {
        let p = &self.proj;
        let mut out = vec![];
        if p.cycle_warning {
            out.push(Issue::Loop);
        }
        for (i, t) in p.tasks.iter().enumerate() {
            if t.summary {
                continue;
            }
            if t.deadline_missed() {
                out.push(Issue::Deadline(i));
            } else if t.percent < 100 && t.finish.date() < self.today {
                out.push(Issue::Overdue(i));
            }
        }
        for r in p.resources.iter().filter(|r| r.overallocated && r.kind == ResKind::Work) {
            let mine: Vec<usize> = (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary && p.tasks[i].duration > 0 && p.tasks[i].has_resource(r.uid)).collect();
            'pairs: for (x, &a) in mine.iter().enumerate() {
                for &b in &mine[x + 1..] {
                    let (ta, tb) = (&p.tasks[a], &p.tasks[b]);
                    let units = |t: &Task| t.assignments.iter().find(|s| s.res == r.uid).map(|s| s.units).unwrap_or(1.0);
                    if ta.start < tb.finish && tb.start < ta.finish && units(ta) + units(tb) > r.max_units + 1e-6 {
                        let (a, b) = if ta.start <= tb.start { (a, b) } else { (b, a) };
                        out.push(Issue::Overbooked { who: r.name.clone(), a, b });
                        break 'pairs;
                    }
                }
            }
        }
        out
    }

    /// Plain description of a problem.
    pub fn issue_text(&self, is: &Issue) -> String {
        let p = &self.proj;
        let name = |i: usize| p.tasks.get(i).map(|t| t.name.clone()).unwrap_or_default();
        match is {
            Issue::Overdue(i) => format!("\"{}\" should have finished {}.", name(*i), relative_days(p.tasks[*i].finish.date(), self.today)),
            Issue::Deadline(i) => format!("\"{}\" ends after its deadline ({}).", name(*i), p.tasks[*i].deadline.map(|d| friendly_date(d.date(), self.today)).unwrap_or_default()),
            Issue::Overbooked { who, a, b } => format!("{who} has two things at the same time: \"{}\" and \"{}\".", name(*a), name(*b)),
            Issue::Loop => "Some tasks wait for each other in a circle, so their dates can't be right. Remove one of the links.".into(),
        }
    }

    // ---- typing a sentence ----

    /// Use what a typed sentence says about the task in row `row` (its name has already been set).
    /// Returns a description of what was understood, or None when it was just a name.
    pub fn apply_quick_add(&mut self, row: usize, q: &QuickAdd) -> Option<String> {
        apply_quick_add(&mut self.proj, row, q, self.today)
    }

    // ---- the helper under a cell being edited ----

    /// The calendar (for dates) or quick lengths (for durations) under a cell being edited.
    pub fn cell_helper(&mut self, ctx: &Context, cell: Rect, e: &CellEdit) -> Option<CellPick> {
        let t = th();
        let is_date = matches!(e.col, Col::Start | Col::Finish);
        let is_dur = e.col == Col::Duration;
        let rect_id = Id::new("cell_helper_rect");
        if !(is_date || is_dur) || e.resource || e.row >= self.proj.tasks.len() {
            ctx.data_mut(|d| d.remove::<Rect>(rect_id));
            return None;
        }
        let mut pick = None;
        let screen = ctx.content_rect();
        let below = cell.bottom() + 330.0 < screen.bottom();
        let at = if below { cell.left_bottom() + vec2(0.0, 4.0) } else { cell.left_top() - vec2(0.0, 4.0) };
        let cal = self.proj.task_calendar(&self.proj.tasks[e.row]);
        let today = self.today;
        let mpd = self.proj.minutes_per_day;
        let mpw = self.proj.minutes_per_week;
        let cur_dur = self.proj.parse_dur(&e.text);
        let fmt = |m: i64| self.proj.fmt_dur(m);
        let area = Area::new(Id::new("cell_helper"))
            .order(Order::Foreground)
            .fixed_pos(at)
            .pivot(if below { Align2::LEFT_TOP } else { Align2::LEFT_BOTTOM })
            .constrain(true)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(t.raised)
                    .stroke(Stroke::new(1.0, t.line))
                    .corner_radius(12.0)
                    .shadow(epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if t.dark { 140 } else { 30 }) })
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        if is_date {
                            let cur = parse_date(&e.text);
                            if let Some(d) = date_picker_ui(ui, Id::new(("cell_date", e.row, e.col == Col::Start)), cur, today, Some(&cal)) {
                                pick = Some(CellPick::Date(d));
                            }
                        } else {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            ui.label(RichText::new("How long does it take?").font(md(12.5)).color(t.ink2));
                            let w = 236.0;
                            // − / +
                            let (r, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
                            let minus = Rect::from_min_size(r.min, vec2(44.0, 34.0));
                            let plus = Rect::from_min_size(pos2(r.right() - 44.0, r.top()), vec2(44.0, 34.0));
                            let mid = Rect::from_min_max(pos2(minus.right() + 6.0, r.top()), pos2(plus.left() - 6.0, r.bottom()));
                            ui.painter().rect(mid, 8.0, t.sunken, Stroke::new(1.0, t.line), StrokeKind::Inside);
                            ui.painter().text(mid.center(), Align2::CENTER_CENTER, cur_dur.map(fmt).unwrap_or_else(|| "?".into()), sb(14.0), t.ink);
                            for (br, sign, id) in [(minus, -1i64, "minus"), (plus, 1, "plus")] {
                                let resp = ui.interact(br, Id::new(("dur_step", id)), Sense::click());
                                ui.painter().rect(br, 8.0, if resp.hovered() { t.hover } else { t.surface }, Stroke::new(1.0, t.line_strong), StrokeKind::Inside);
                                ui.painter().text(br.center(), Align2::CENTER_CENTER, if sign < 0 { "−" } else { "+" }, sb(18.0), t.ink);
                                if resp.on_hover_text(if sign < 0 { "One day shorter" } else { "One day longer" }).clicked() {
                                    let base = cur_dur.unwrap_or(0);
                                    // whole days, never below a day (use 0 days for a milestone)
                                    let days = (base as f64 / mpd.max(1) as f64).round() as i64 + sign;
                                    pick = Some(CellPick::Duration((days.max(if base == 0 { 0 } else { 1 })) * mpd));
                                }
                            }
                            let chips: [(&str, i64); 6] = [("1 day", mpd), ("2 days", 2 * mpd), ("3 days", 3 * mpd), ("1 week", mpw), ("2 weeks", 2 * mpw), ("Milestone", 0)];
                            for row in chips.chunks(3) {
                                let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                                let bw = (w - 12.0) / 3.0;
                                for (k, (label, m)) in row.iter().enumerate() {
                                    let br = Rect::from_min_size(pos2(r.left() + k as f32 * (bw + 6.0), r.top()), vec2(bw, 30.0));
                                    let resp = ui.interact(br, Id::new(("dur_chip", *label)), Sense::click());
                                    let on = cur_dur == Some(*m);
                                    ui.painter().rect(br, 8.0, if on { t.accent_soft } else if resp.hovered() { t.hover } else { t.sunken }, Stroke::new(1.0, if on { t.accent } else { t.line }), StrokeKind::Inside);
                                    ui.painter().text(br.center(), Align2::CENTER_CENTER, *label, md(12.5), if on { t.accent_ink } else { t.ink });
                                    let resp = if *m == 0 { resp.on_hover_text("A moment with no length, like \"Party time!\"") } else { resp };
                                    if resp.clicked() {
                                        pick = Some(CellPick::Duration(*m));
                                    }
                                }
                            }
                            ui.label(RichText::new("Or type it: 3d, 2w, 4h").font(rg(11.5)).color(t.ink3));
                        }
                    });
            });
        ctx.data_mut(|d| d.insert_temp(rect_id, area.response.rect));
        pick
    }

    /// Whether the pointer is over the helper shown under the cell being edited.
    pub fn pointer_on_cell_helper(&self, ctx: &Context) -> bool {
        let r: Option<Rect> = ctx.data(|d| d.get_temp(Id::new("cell_helper_rect")));
        match (r, ctx.pointer_latest_pos()) {
            (Some(r), Some(p)) => r.expand(4.0).contains(p),
            _ => false,
        }
    }

    // ---- celebrations ----

    pub fn celebrate(&mut self, ctx: &Context, big: bool) {
        if self.shot.is_some() {
            return;
        }
        let screen = ctx.content_rect();
        let origin = if big { pos2(screen.center().x, screen.bottom() + 10.0) } else { ctx.pointer_latest_pos().unwrap_or(screen.center()) };
        self.confetti = Some(Confetti { at: ctx.input(|i| i.time), origin, big });
    }

    pub fn draw_confetti(&mut self, ctx: &Context) {
        let Some(c) = &self.confetti else { return };
        let now = ctx.input(|i| i.time);
        let age = (now - c.at) as f32;
        let life = if c.big { 2.8 } else { 1.5 };
        if age > life {
            self.confetti = None;
            return;
        }
        ctx.request_repaint();
        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("confetti")));
        let n = if c.big { 180 } else { 60 };
        let fade = ((life - age) / 0.5).clamp(0.0, 1.0);
        for k in 0..n {
            let a0 = if c.big { -150.0 } else { -160.0 };
            let a1 = if c.big { -30.0 } else { -20.0 };
            let ang = (a0 + (a1 - a0) * hash01(k, 1)).to_radians();
            let speed = if c.big { 700.0 + 600.0 * hash01(k, 2) } else { 260.0 + 340.0 * hash01(k, 2) };
            let delay = hash01(k, 7) * if c.big { 0.5 } else { 0.08 };
            let tt = (age - delay).max(0.0);
            let g = 900.0;
            let pos = c.origin + vec2(ang.cos() * speed * tt + (tt * 6.0 + k as f32).sin() * 12.0, ang.sin() * speed * tt + 0.5 * g * tt * tt);
            let s = 3.0 + 4.0 * hash01(k, 3);
            let rot = tt * (4.0 + 8.0 * hash01(k, 4)) + k as f32;
            let col = phase((hash01(k, 5) * 8.0) as usize).gamma_multiply(fade);
            let (sn, cs) = rot.sin_cos();
            let corner = |x: f32, y: f32| pos + vec2(x * cs - y * sn, x * sn + y * cs);
            p.add(Shape::convex_polygon(vec![corner(-s, -s * 0.5), corner(s, -s * 0.5), corner(s, s * 0.5), corner(-s, s * 0.5)], col, Stroke::NONE));
        }
    }

    // ---- first-run tips ----

    pub fn draw_tips(&mut self, ctx: &Context) {
        if self.prefs.tips_done || self.shot.is_some() || self.dialog.is_some() || self.palette.is_some() || self.show_welcome() {
            return;
        }
        // skip tips whose target isn't on screen (e.g. Simple mode's switch while collapsed)
        while self.tip_step < TIPS.len() && !self.anchors.contains_key(TIPS[self.tip_step].0) {
            self.tip_step += 1;
        }
        if self.tip_step >= TIPS.len() {
            self.prefs.tips_done = true;
            self.save_prefs();
            return;
        }
        let (key, title, text) = TIPS[self.tip_step];
        let anchor = self.anchors[key];
        let t = th();
        // pulse around the target
        let now = ctx.input(|i| i.time) as f32;
        let pulse = (now * 3.0).sin() * 0.5 + 0.5;
        let lp = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("tip_ring")));
        lp.rect_stroke(anchor.expand(3.0 + 2.0 * pulse), 10.0, Stroke::new(2.0, t.accent.gamma_multiply(0.5 + 0.5 * pulse)), StrokeKind::Outside);
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        let at = pos2(anchor.right() + 16.0, anchor.center().y - 26.0);
        let mut next = false;
        let mut skip = false;
        let last = self.tip_step + 1 == TIPS.len();
        let step = self.tip_step;
        let resp = Area::new(Id::new("tip_bubble")).order(Order::Foreground).fixed_pos(at).constrain(true).show(ctx, |ui| {
            Frame::NONE
                .fill(t.raised)
                .stroke(Stroke::new(1.5, t.accent))
                .corner_radius(12.0)
                .shadow(epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(if t.dark { 150 } else { 40 }) })
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(290.0);
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).font(sb(15.0)).color(t.ink));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} of {}", step + 1, TIPS.len())).font(md(11.5)).color(t.ink3));
                        });
                    });
                    ui.label(RichText::new(text).font(rg(13.5)).color(t.ink2));
                    ui.horizontal(|ui| {
                        let b = Button::new(RichText::new(if last { "Got it" } else { "Next" }).font(md(13.5)).color(t.on_accent)).fill(t.accent).stroke(Stroke::NONE).min_size(vec2(76.0, 30.0));
                        if ui.add(b).clicked() {
                            next = true;
                        }
                        if !last && ui.add(Button::new(RichText::new("Skip tips").font(md(13.0)).color(t.ink2)).frame(false)).clicked() {
                            skip = true;
                        }
                    });
                });
        });
        // arrow pointing at the target
        let r = resp.response.rect;
        let ay = anchor.center().y.clamp(r.top() + 14.0, r.bottom() - 14.0);
        let ap = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("tip_arrow")));
        if r.left() > anchor.right() {
            ap.add(Shape::convex_polygon(vec![pos2(r.left() + 1.0, ay - 8.0), pos2(r.left() - 8.0, ay), pos2(r.left() + 1.0, ay + 8.0)], t.accent, Stroke::NONE));
        }
        if next {
            self.tip_step += 1;
            if self.tip_step >= TIPS.len() {
                self.prefs.tips_done = true;
                self.save_prefs();
            }
        }
        if skip {
            self.prefs.tips_done = true;
            self.save_prefs();
        }
    }

    // ---- welcome screen ----

    pub fn show_welcome(&self) -> bool {
        self.proj.tasks.is_empty() && self.path.is_none() && !self.welcome_hidden && matches!(self.view, View::Grid | View::Board | View::Gantt | View::Calendar)
    }

    pub fn welcome_view(&mut self, ui: &mut Ui) {
        let t = th();
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let p = ui.painter_at(full);
        p.rect_filled(full, 0.0, t.surface);
        // a phone: one column, smaller type, and the page scrolls
        let narrow = full.width() < 560.0;
        let maxw = 860.0f32.min(full.width() - if narrow { 24.0 } else { 48.0 });
        let left = full.center().x - maxw / 2.0;
        if ui.rect_contains_pointer(full) && self.dialog.is_none() && self.menu.is_none() && self.palette.is_none() {
            self.welcome_scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.welcome_scroll = self.welcome_scroll.max(0.0);
        let top = full.top() + (full.height() * 0.07).clamp(if narrow { 16.0 } else { 24.0 }, 70.0) - self.welcome_scroll;
        let mut y = top;
        // centered text, wrapped to the page's width; returns its height
        let centered = |text: &str, font: FontId, color: Color32, top: f32| -> f32 {
            let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, maxw);
            job.halign = Align::Center;
            let g = p.layout_job(job);
            let h = g.size().y;
            p.galley(pos2(full.center().x, top), g, color);
            h
        };

        // pick up unsaved work from last time
        if let Some(name) = self.recovery_name.clone() {
            let text = format!("You have an unsaved plan from last time: \"{name}\"");
            let (br, msg) = if narrow {
                // the message on top, the buttons under it
                let msg = p.layout(text, md(14.0), t.accent_ink, maxw - 64.0);
                (Rect::from_min_size(pos2(left, y), vec2(maxw, msg.size().y + 76.0)), msg)
            } else {
                (Rect::from_min_size(pos2(left, y), vec2(maxw, 58.0)), trunc(&p, &text, md(14.0), t.accent_ink, maxw - 260.0))
            };
            p.rect(br, 12.0, t.accent_soft, Stroke::new(1.0, mix(t.accent, t.surface, 0.5)), StrokeKind::Inside);
            let (cr, xr) = if narrow {
                icon(&p, Icon::Undo, pos2(br.left() + 26.0, br.top() + 16.0 + 9.0), 17.0, t.accent);
                p.galley(pos2(br.left() + 48.0, br.top() + 16.0), msg, t.accent_ink);
                let by = br.bottom() - 14.0 - 34.0;
                (Rect::from_min_size(pos2(br.right() - 14.0 - 124.0, by), vec2(124.0, 34.0)), Rect::from_min_size(pos2(br.right() - 14.0 - 124.0 - 8.0 - 34.0, by), vec2(34.0, 34.0)))
            } else {
                icon(&p, Icon::Undo, pos2(br.left() + 26.0, br.center().y), 17.0, t.accent);
                put(&p, pos2(br.left() + 48.0, br.center().y), msg, t.accent_ink);
                (Rect::from_min_size(pos2(br.right() - 186.0, br.center().y - 17.0), vec2(124.0, 34.0)), Rect::from_min_size(pos2(br.right() - 50.0, br.center().y - 17.0), vec2(34.0, 34.0)))
            };
            if draw_button(ui, cr, Id::new("recover_go"), Btn::Primary, None, "Continue it", true, false).clicked() {
                self.actions.push(Action::RestoreRecovery);
            }
            if draw_button(ui, xr, Id::new("recover_x"), Btn::Ghost, Some(Icon::Close), "", true, false).on_hover_text("Throw it away").clicked() {
                self.actions.push(Action::DiscardRecovery);
            }
            y = br.bottom() + if narrow { 20.0 } else { 26.0 };
        }

        y += centered("What do you want to plan?", display(if narrow { 24.0 } else { 30.0 }), t.ink, y) + 8.0;
        y += centered("Start from an example or from an empty plan. You can change everything later.", rg(if narrow { 14.0 } else { 15.0 }), t.ink2, y) + if narrow { 20.0 } else { 26.0 };

        // cards
        let mut cards: Vec<(String, Icon, String, String, Action)> = vec![("blank".into(), Icon::Plus, "Start from scratch".into(), "An empty plan. Type your first task and go.".into(), Action::StartBlank)];
        for tp in crate::templates::TEMPLATES.iter() {
            cards.push((tp.id.into(), tp.icon, tp.name.into(), tp.blurb.into(), Action::LoadTemplate(tp.id)));
        }
        cards.push(("sample".into(), Icon::Layers, "Office move".into(), "A bigger example with people and progress".into(), Action::LoadSample));
        let gap = 14.0;
        let cols = if maxw >= 760.0 { 3 } else if maxw >= 500.0 { 2 } else { 1 };
        let cw = (maxw - gap * (cols as f32 - 1.0)) / cols as f32;
        let ch = if narrow { 84.0 } else { 96.0 };
        for (k, (id, ic, name, blurb, act)) in cards.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(left + (k % cols) as f32 * (cw + gap), y + (k / cols) as f32 * (ch + gap)), vec2(cw, ch));
            let resp = ui.interact(r, Id::new(("welcome_card", id.as_str())), Sense::click());
            let hov = resp.hovered();
            let first = k == 0;
            shadow(&p, r, 12.0, if hov { 16 } else { 6 }, if hov { 4 } else { 1 });
            p.rect(r, 12.0, if hov { t.raised } else { t.surface }, Stroke::new(if hov || first { 1.5 } else { 1.0 }, if hov || first { t.accent } else { t.line }), StrokeKind::Inside);
            let col = if first { t.accent } else { phase(k) };
            let ic_c = pos2(r.left() + 34.0, r.center().y);
            p.circle_filled(ic_c, 20.0, mix(t.surface, col, if t.dark { 0.25 } else { 0.14 }));
            icon(&p, ic, ic_c, 18.0, col);
            let tg = trunc(&p, &name, sb(15.5), t.ink, cw - 86.0);
            let bg = p.layout(blurb.clone(), rg(12.5), t.ink2, cw - 86.0);
            let block = tg.size().y + 4.0 + bg.size().y.min(36.0);
            let top = r.center().y - block / 2.0;
            p.galley(pos2(r.left() + 66.0, top), tg.clone(), t.ink);
            p.with_clip_rect(Rect::from_min_size(pos2(r.left() + 66.0, top + tg.size().y + 4.0), vec2(cw - 80.0, 36.0)))
                .galley(pos2(r.left() + 66.0, top + tg.size().y + 4.0), bg, t.ink2);
            if hov {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.actions.push(act);
            }
        }
        let rows = 6usize.div_ceil(cols);
        y += rows as f32 * (ch + gap) + 14.0;

        // open a file
        let or = Rect::from_min_size(pos2(full.center().x - 130.0, y), vec2(260.0, 38.0));
        if draw_button(ui, or, Id::new("welcome_open"), Btn::Outline, Some(Icon::Folder), "Open a project or spreadsheet…", true, false).on_hover_text("Microsoft Project (.mpp, .mpt, .xml, .mpx), PlanDeck files, or a task list in a spreadsheet (.csv, .tsv)").clicked() {
            self.actions.push(Action::Open);
        }
        y = or.bottom() + 14.0;
        let recent = self.recent_files();
        if !recent.is_empty() {
            p.text(pos2(full.center().x, y + 8.0), Align2::CENTER_CENTER, "Recent", md(12.0), t.ink3);
            y += 22.0;
            for path in recent.into_iter().take(4) {
                let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let g = p.layout_no_wrap(name, md(13.5), t.accent_ink);
                let r = Rect::from_center_size(pos2(full.center().x, y + 12.0), g.size() + vec2(16.0, 8.0));
                let resp = ui.interact(r, Id::new(("welcome_recent", path.to_string_lossy().to_string())), Sense::click());
                if resp.hovered() {
                    p.rect_filled(r, 6.0, t.hover);
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                p.galley(r.min + vec2(8.0, 4.0), g, t.accent_ink);
                if resp.on_hover_text(path.to_string_lossy()).clicked() {
                    self.actions.push(Action::OpenPath(path.clone()));
                }
                y += 28.0;
            }
        }
        // how far the page can scroll
        let content_h = y + 20.0 - top;
        self.welcome_scroll = self.welcome_scroll.min((content_h - full.height()).max(0.0));
    }

    // ---- recovery ----

    /// Keep a copy of an untitled project with unsaved changes, so closing the window (or a
    /// crash) never loses it. Written at most every 15 seconds.
    pub fn recovery_tick(&mut self, ctx: &Context) {
        if self.shot.is_some() || self.path.is_some() || !self.dirty || self.proj.tasks.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.recovery_at < 15.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs(15));
            return;
        }
        self.recovery_at = now;
        self.write_recovery();
    }

    pub fn write_recovery(&mut self) {
        if self.shot.is_some() || self.path.is_some() || self.proj.tasks.is_empty() {
            return;
        }
        if let Some(rp) = recovery_path() {
            if let Some(dir) = rp.parent() {
                crate::storage::create_dir_all(dir);
            }
            let _ = crate::files::save_native(&self.proj, &rp);
        }
    }

    /// Closing with unsaved changes without asking when nothing can be lost: an untitled plan
    /// is kept as the recovery copy (offered next time), and a saved project with auto save on
    /// is saved. Returns false when the "Save changes?" question is still needed.
    pub fn quit_quietly(&mut self) -> bool {
        if self.shot.is_some() {
            return true;
        }
        if self.path.is_none() {
            if self.proj.tasks.is_empty() {
                return true;
            }
            self.write_recovery();
            return recovery_path().is_some_and(|p| crate::storage::exists(&p));
        }
        if self.prefs.autosave {
            if let Some(p) = self.path.clone() {
                return self.save_to(p);
            }
        }
        false
    }

    pub fn clear_recovery(&mut self) {
        if self.shot.is_some() {
            return;
        }
        if let Some(rp) = recovery_path() {
            crate::storage::remove(&rp);
        }
        self.recovery_name = None;
    }

    /// The name of the plan in the recovery copy, if there is one.
    pub fn find_recovery() -> Option<String> {
        let rp = recovery_path()?;
        if !crate::storage::exists(&rp) {
            return None;
        }
        crate::files::open_any(&rp).ok().filter(|p| !p.tasks.is_empty()).map(|p| p.name)
    }

    pub fn restore_recovery(&mut self) {
        let Some(rp) = recovery_path() else { return };
        match crate::files::open_any(&rp) {
            Ok(mut p) => {
                p.schedule();
                self.proj = p;
                self.apply_column_prefs();
                self.path = None;
                self.mpp_base = None;
                self.dirty = true;
                self.undo.clear();
                self.redo.clear();
                self.sel = if self.proj.tasks.is_empty() { vec![] } else { vec![0] };
                self.reset_view_for_project();
                self.recovery_name = None;
                self.status = "Picked up where you left off. Save it to keep it as a file.".into();
            }
            Err(e) => {
                self.recovery_name = None;
                self.status = format!("Couldn't read the unsaved plan: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj() -> Project {
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let mut p = Project::new_blank(today);
        for (k, n) in ["Buy flour", "Pick a date and a place", "Make the guest list"].iter().enumerate() {
            let mut t = Task::new(k as u32 + 1, n, p.minutes_per_day);
            t.level = 1;
            p.tasks.push(t);
        }
        p.next_uid = 4;
        let uid = p.alloc_res_uid();
        p.resources.push(Resource::new(uid, "Sam Rivera"));
        p.schedule();
        p
    }

    #[test]
    fn sentence_with_everything() {
        let p = proj();
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let q = parse_quick_add(&p, "Bake cake 2 days after Buy flour @Sam", today, None);
        assert_eq!(q.name, "Bake cake");
        assert_eq!(q.duration, Some(2 * p.minutes_per_day));
        assert_eq!(q.after, vec![0]);
        assert_eq!(q.people, vec!["Sam Rivera".to_string()]);
    }

    #[test]
    fn a_mention_takes_the_whole_name() {
        let p = proj();
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let q = parse_quick_add(&p, "Bake cake @Sam Rivera 2 days", today, None);
        assert_eq!(q.name, "Bake cake");
        assert_eq!(q.people, vec!["Sam Rivera".to_string()]);
        assert_eq!(q.duration, Some(2 * p.minutes_per_day));
        // a first name followed by an ordinary word keeps the word
        let q = parse_quick_add(&p, "Bake @Sam cake", today, None);
        assert_eq!(q.name, "Bake cake");
    }

    #[test]
    fn plain_names_stay_names() {
        let p = proj();
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        for s in ["Buy 2 days of food", "Party time!", "Meet after school", "Call Bob"] {
            let q = parse_quick_add(&p, s, today, None);
            assert_eq!(q.name, s, "{s}");
            assert!(!q.understood_anything(), "{s}");
        }
    }

    #[test]
    fn dates_people_and_lengths_at_the_end() {
        let p = proj();
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap(); // a Friday
        let q = parse_quick_add(&p, "Send invitations tomorrow, Sam", today, None);
        assert_eq!(q.name, "Send invitations");
        assert_eq!(q.start, Some(today + Duration::days(1)));
        assert_eq!(q.people, vec!["Sam Rivera".to_string()]);
        let q = parse_quick_add(&p, "Decorate on Monday for 3d", today, None);
        assert_eq!(q.name, "Decorate");
        assert_eq!(q.start, NaiveDate::from_ymd_opt(2026, 12, 7));
        assert_eq!(q.duration, Some(3 * p.minutes_per_day));
        let q = parse_quick_add(&p, "Order the cake after pick a date and a place", today, None);
        assert_eq!(q.name, "Order the cake");
        assert_eq!(q.after, vec![1]);
        let q = parse_quick_add(&p, "Clean up after #3 a week", today, None);
        assert_eq!(q.name, "Clean up");
        assert_eq!(q.after, vec![2]);
        assert_eq!(q.duration, Some(p.minutes_per_week));
        let q = parse_quick_add(&p, "Holiday on Dec 24", today, None);
        assert_eq!(q.name, "Holiday");
        assert_eq!(q.start, NaiveDate::from_ymd_opt(2026, 12, 24));
    }

    #[test]
    fn relative_words() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        assert_eq!(relative_days(d, d), "today");
        assert_eq!(relative_days(d + Duration::days(1), d), "tomorrow");
        assert_eq!(relative_days(d + Duration::days(5), d), "in 5 days");
        assert_eq!(relative_days(d + Duration::days(14), d), "in 2 weeks");
        assert_eq!(relative_days(d - Duration::days(3), d), "3 days ago");
    }

    #[test]
    fn explains_a_linked_task() {
        let mut p = proj();
        let u0 = p.tasks[0].uid;
        p.tasks[1].preds.push(crate::model::Link { pred: u0, kind: LinkType::FS, lag: 0 });
        p.schedule();
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let why = why_for(&p, 1, today);
        assert!(why[0].contains("comes after \"Buy flour\""), "{why:?}");
        let why = why_for(&p, 0, today);
        assert!(why[0].contains("starts when the project starts"), "{why:?}");
    }

    fn why_for(p: &Project, i: usize, today: NaiveDate) -> Vec<String> {
        explain_dates(p, i, today)
    }
}
