//! Plain-language UX: welcome screen, friendly dates, date explanations, issues & fixes,
//! quick-add sentence parser, date/duration pickers, confetti, first-run tips, and recovery.

use crate::{app::*, icons::{draw as icon, Icon}, model::*, modern::*};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Weekday};
use egui::*;
use std::path::PathBuf;

// ---- Friendly dates & small helpers ----
pub fn friendly_date(d: NaiveDate, today: NaiveDate) -> String { d.format(if d.year() == today.year() { "%a, %b %-d" } else { "%b %-d, %Y" }).to_string() }
pub fn relative_days(d: NaiveDate, today: NaiveDate) -> String {
    let n = (d - today).num_days();
    match n {
        0 => "today".into(), 1 => "tomorrow".into(), -1 => "yesterday".into(),
        2..=13 => format!("in {n} days"), -13..=-2 => format!("{} days ago", -n),
        _ => {
            let a = n.abs();
            let (v, u) = if a < 60 { ((a as f64 / 7.0).round() as i64, "week") } else if a < 730 { ((a as f64 / 30.4).round() as i64, "month") } else { ((a as f64 / 365.0).round() as i64, "year") };
            let s = if v == 1 { "" } else { "s" };
            if n > 0 { format!("in {v} {u}{s}") } else { format!("{v} {u}{s} ago") }
        }
    }
}
pub fn short_name(s: &str) -> String { if s.chars().count() <= 22 { s.to_string() } else { format!("{}…", s.chars().take(20).collect::<String>().trim_end()) } }
fn first_of_month(d: NaiveDate) -> NaiveDate { NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap() }
fn next_weekday(from: NaiveDate, wd: Weekday, allow_same: bool) -> NaiveDate {
    let mut d = if allow_same { from } else { from + Duration::days(1) };
    while d.weekday() != wd { d += Duration::days(1); }
    d
}
fn day_step(base: i64, sign: i64, mpd: i64) -> i64 { let m = mpd.max(1); if sign > 0 { base + m } else if base > m { (base - m).max(m) } else { base } }
fn hash01(k: u32, salt: u32) -> f32 {
    let mut h = k.wrapping_mul(2654435761) ^ salt.wrapping_mul(40503);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h ^ (h >> 16)) % 10000) as f32 / 10000.0
}

// ---- Types & constants ----
#[derive(Clone, Debug)]
pub enum Issue { Overdue(usize), Deadline(usize), Overbooked { who: String, a: usize, b: usize }, Loop }

#[derive(Debug, Default, PartialEq)]
pub struct QuickAdd { pub name: String, pub duration: Option<i64>, pub start: Option<NaiveDate>, pub after: Vec<usize>, pub people: Vec<String> }
impl QuickAdd { pub fn understood_anything(&self) -> bool { self.duration.is_some() || self.start.is_some() || !self.after.is_empty() || !self.people.is_empty() } }

pub enum CellPick { Date(NaiveDate), Duration(i64) }
pub struct Confetti { pub at: f64, pub origin: Pos2, pub big: bool }
pub const TIPS: [(&str, &str, &str); 4] = [
    ("new_task", "Add a task", "Click here to add a task, or just start typing. Press Enter to add the next one.\n\nTip: type a sentence like \"Bake cake 2 days after Buy flour @Sam\"."),
    ("nav_board", "Move cards around", "The Board shows your tasks as cards. Drag a card to \"In progress\" or \"Completed\"."),
    ("nav_timeline", "See it on a timeline", "Drag a bar to move it, drag its right end to make it longer, and drag the little dot at its end onto another bar to link them."),
    ("simple_toggle", "Need more tools?", "Turn Simple mode off to see every Microsoft Project tool. You can switch back any time."),
];
const RECOVERY_SLOTS: usize = 4;
const DUR_UNITS: [&str; 17] = ["day", "days", "d", "week", "weeks", "wk", "wks", "w", "hour", "hours", "hr", "hrs", "h", "month", "months", "mo", "mos"];

// ---- Quick-add sentence parser ----
fn known_person(p: &Project, s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches(['.', '!', ',']);
    if s.is_empty() { return None; }
    if let Some(r) = p.resources.iter().find(|r| r.name.eq_ignore_ascii_case(s)) { return Some(r.name.clone()); }
    let firsts: Vec<_> = p.resources.iter().filter(|r| r.name.split_whitespace().next().is_some_and(|f| f.eq_ignore_ascii_case(s))).collect();
    (firsts.len() == 1).then(|| firsts[0].name.clone())
}
fn find_task(p: &Project, s: &str, skip: Option<usize>) -> Option<usize> {
    let s = s.trim().trim_end_matches(['.', '!', ',']).trim();
    if s.is_empty() { return None; }
    if let Some(n) = s.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) { return (n >= 1 && n <= p.tasks.len() && Some(n - 1) != skip).then_some(n - 1); }
    let low = s.to_lowercase();
    let cands = |f: &dyn Fn(&str) -> bool| -> Vec<usize> { (0..p.tasks.len()).filter(|&i| Some(i) != skip && f(&p.tasks[i].name.to_lowercase())).collect() };
    if let Some(&i) = cands(&|n| n == low).first() { return Some(i); }
    if low.split_whitespace().count() >= 2 {
        let pre = cands(&|n| n.strip_prefix(low.as_str()).is_some_and(|r| r.starts_with(' ')));
        if pre.len() == 1 { return Some(pre[0]); }
    }
    None
}
fn parse_weekday(w: &str) -> Option<Weekday> {
    const DAYS: [(&str, Weekday); 7] = [("monday", Weekday::Mon), ("tuesday", Weekday::Tue), ("wednesday", Weekday::Wed), ("thursday", Weekday::Thu), ("friday", Weekday::Fri), ("saturday", Weekday::Sat), ("sunday", Weekday::Sun)];
    DAYS.iter().find(|(n, _)| *n == w || &n[..3] == w).map(|(_, d)| *d)
}
fn tail_duration(p: &Project, words: &[&str]) -> Option<(usize, i64)> {
    let (n, low) = (words.len(), |w: &str| w.to_lowercase());
    if n >= 2 && ["in", "within", "at"].contains(&low(words[n - 2]).as_str()) { return None; }
    if n >= 1 {
        let (w, digits) = (words[n - 1], words[n - 1].trim_end_matches(char::is_alphabetic));
        if !digits.is_empty() && digits.parse::<f64>().is_ok() && DUR_UNITS.contains(&&w[digits.len()..]) { if let Some(m) = p.parse_dur(&low(w)) { return Some((1, m)); } }
    }
    if n >= 2 {
        let (a, u) = (low(words[n - 2]), low(words[n - 1]));
        let often = n >= 3 && ["once", "twice", "every", "per", "each"].contains(&low(words[n - 3]).as_str());
        if DUR_UNITS.contains(&u.as_str()) && !often && !["every", "per", "each"].contains(&a.as_str()) {
            let num = match a.as_str() { "a" | "an" | "one" => Some("1".into()), "two" => Some("2".into()), "three" => Some("3".into()), "half" => Some("0.5".into()), _ => { let r = a.replace(',', "."); r.parse::<f64>().ok().map(|_| r) } };
            if let Some(m) = num.and_then(|num| p.parse_dur(&format!("{num} {u}"))) { return Some((2, m)); }
        }
    }
    None
}
fn tail_start(s: &str, lower: &str, today: NaiveDate) -> Option<(String, NaiveDate)> {
    let ws: Vec<&str> = s.split_whitespace().collect();
    let n = ws.len();
    let last = if n >= 1 { ws[n - 1].to_lowercase() } else { String::new() };
    let last2 = if n >= 2 { format!("{} {last}", ws[n - 2].to_lowercase()) } else { String::new() };
    let is_for = |k: usize| n > k && ws[n - k - 1].eq_ignore_ascii_case("for");
    let found = if (last2 == "next week" && is_for(2)) || (matches!(last.as_str(), "today" | "tomorrow") && is_for(1)) { None }
        else if n >= 2 && last2 == "next week" { Some((2, next_weekday(today, Weekday::Mon, false))) }
        else if n >= 2 && matches!(last.as_str(), "today" | "tomorrow") { Some((1 + usize::from(ws[n - 2].eq_ignore_ascii_case("from") || ws[n - 2].eq_ignore_ascii_case("starting")), today + Duration::days(i64::from(last == "tomorrow")))) }
        else if n >= 3 && ws[n - 2].eq_ignore_ascii_case("on") { parse_weekday(&last).map(|wd| (2, next_weekday(today, wd, true))) }
        else { None };
    if let Some((k, d)) = found {
        if n <= k { return None; }
        let mut keep = &ws[..n - k];
        if keep.last().is_some_and(|w| w.eq_ignore_ascii_case("on") || w.eq_ignore_ascii_case("starting")) { keep = &keep[..keep.len() - 1]; }
        return Some((keep.join(" "), d));
    }
    let pos = lower.rfind(" on ")?;
    let cand = s[pos + 4..].trim().trim_end_matches(['.', ',']);
    let d = parse_date(cand).or_else(|| parse_date(&format!("{cand} {}", today.year())).map(|d| if d < today - Duration::days(60) { d.with_year(d.year() + 1).unwrap_or(d) } else { d }))?;
    Some((s[..pos].to_string(), d))
}

pub fn parse_quick_add(p: &Project, text: &str, today: NaiveDate, skip: Option<usize>) -> QuickAdd {
    let (mut q, mut words, all, mut k) = (QuickAdd::default(), vec![], text.split_whitespace().collect::<Vec<_>>(), 0);
    let clean = |s: &str| s.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'').to_string();
    while k < all.len() {
        let w = all[k]; k += 1;
        let Some(n) = w.strip_prefix('@').map(clean).filter(|n| n.starts_with(char::is_alphabetic)) else { words.push(w.to_string()); continue };
        let best = (1..=3.min(all.len() - k)).rev().find_map(|extra| {
            let full = std::iter::once(n.clone()).chain(all[k..k + extra].iter().map(|x| clean(x))).collect::<Vec<_>>().join(" ");
            p.resources.iter().find(|r| r.name.eq_ignore_ascii_case(&full)).map(|r| (extra, r.name.clone()))
        });
        match best { Some((extra, name)) => { k += extra; q.people.push(name); } None => q.people.push(known_person(p, &n).unwrap_or(n)) }
    }
    let mut s = words.join(" ");
    for _ in 0..8 {
        s = s.trim().trim_end_matches([',', ';', '.']).trim().to_string();
        let lower = s.to_ascii_lowercase();
        if let Some((pos, name)) = lower.rfind(", ").and_then(|pos| known_person(p, &s[pos + 2..]).map(|n| (pos, n))) { q.people.insert(0, name); s.truncate(pos); continue; }
        let (mut hit, mut search) = (false, lower.len());
        while let Some(pos) = lower[..search].rfind(" after ") {
            let rest = &s[pos + 7..];
            let found = find_task(p, rest, skip).map(|i| vec![i]).or_else(|| {
                let parts: Vec<Option<usize>> = rest.split(" and ").flat_map(|x| x.split(',')).map(|x| find_task(p, x, skip)).collect();
                (parts.len() > 1 && parts.iter().all(Option::is_some)).then(|| parts.into_iter().flatten().collect())
            });
            if let Some(rows) = found { for r in rows { if !q.after.contains(&r) { q.after.push(r); } } s.truncate(pos); hit = true; break; }
            search = pos;
        }
        if hit { continue; }
        if q.start.is_none() { if let Some((rest, d)) = tail_start(&s, &lower, today) { (s, q.start) = (rest, Some(d)); continue; } }
        if q.duration.is_none() {
            let ws: Vec<&str> = s.split_whitespace().collect();
            if let Some((k, m)) = tail_duration(p, &ws).filter(|&(k, _)| ws.len() > k) {
                let mut keep = ws[..ws.len() - k].to_vec();
                if keep.len() > 1 && keep.last().is_some_and(|w| ["for", "takes", "lasting"].contains(&w.to_lowercase().as_str())) { keep.pop(); }
                (s, q.duration) = (keep.join(" "), Some(m)); continue;
            }
        }
        break;
    }
    q.name = s.trim().trim_end_matches([',', ';']).trim().to_string();
    if q.name.is_empty() { QuickAdd { name: text.trim().to_string(), ..Default::default() } } else { q }
}

pub fn apply_quick_add(proj: &mut Project, row: usize, q: &QuickAdd, today: NaiveDate) -> Option<String> {
    if !q.understood_anything() || row >= proj.tasks.len() { return None; }
    let mut said = vec![];
    if let Some(d) = q.duration { proj.set_duration(row, d); said.push(proj.fmt_dur(d)); }
    if let Some(day) = q.start {
        let dt = proj.task_calendar(&proj.tasks[row]).day_start(day);
        proj.set_start(row, dt); said.push(format!("starting {}", friendly_date(day, today)));
    }
    let (su, mut names) = (proj.tasks[row].uid, vec![]);
    for &a in &q.after {
        let Some(pt) = proj.tasks.get(a) else { continue };
        let pu = pt.uid;
        if pu == su || proj.tasks[row].preds.iter().any(|l| l.pred == pu) || proj.creates_cycle(pu, su) { continue; }
        names.push(format!("\"{}\"", pt.name));
        proj.tasks[row].preds.push(crate::model::Link { pred: pu, kind: LinkType::FS, lag: 0 });
    }
    if !names.is_empty() { said.push(format!("after {}", names.join(" and "))); }
    if !q.people.is_empty() {
        let mut all: Vec<String> = proj.tasks[row].resource_uids().filter_map(|u| proj.res_by_uid(u)).map(|r| r.name.clone()).collect();
        for n in &q.people { if !all.iter().any(|x| x.eq_ignore_ascii_case(n)) { all.push(n.clone()); } }
        proj.set_resource_names(row, &all.join(", ")); said.push(format!("for {}", q.people.join(" and ")));
    }
    Some(said.join(", "))
}

// ---- Shared popup & chip-grid helpers + calendar picker ----
fn popup_frame(stroke: Stroke, margin: i8, off_y: i8, blur: u8, alpha: (u8, u8)) -> Frame {
    let t = th();
    Frame::NONE.fill(t.raised).stroke(stroke).corner_radius(12.0).inner_margin(Margin::same(margin))
        .shadow(epaint::Shadow { offset: [0, off_y], blur, spread: 0, color: Color32::from_black_alpha(if t.dark { alpha.0 } else { alpha.1 }) })
}

fn chip_grid<T: Copy + PartialEq>(ui: &mut Ui, id: Id, w: f32, cols: usize, font_sz: f32, cur: Option<T>, items: &[(&str, T, Option<String>)]) -> Option<T> {
    let (t, bw, mut picked) = (th(), (w - 6.0 * (cols as f32 - 1.0)) / cols as f32, None);
    for row in items.chunks(cols) {
        let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        for (k, (label, val, tip)) in row.iter().enumerate() {
            let br = Rect::from_min_size(pos2(r.left() + k as f32 * (bw + 6.0), r.top()), vec2(bw, 30.0));
            let (mut resp, on) = (ui.interact(br, id.with(*label), Sense::click()), cur == Some(*val));
            ui.painter().rect(br, 8.0, if on { t.accent_soft } else if resp.hovered() { t.hover } else { t.sunken }, Stroke::new(1.0, if on { t.accent } else { t.line }), StrokeKind::Inside);
            ui.painter().text(br.center(), Align2::CENTER_CENTER, *label, md(font_sz), if on { t.accent_ink } else { t.ink });
            if resp.hovered() { ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
            if let Some(tip) = tip { resp = resp.on_hover_text(tip); }
            if resp.clicked() { picked = Some(*val); }
        }
    }
    picked
}

pub fn date_picker_ui(ui: &mut Ui, id: Id, current: Option<NaiveDate>, today: NaiveDate, cal: Option<&Cal>) -> Option<NaiveDate> {
    let (t, cell, w) = (th(), 34.0, 7.0 * 34.0);
    let mut month: NaiveDate = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| first_of_month(current.unwrap_or(today)));
    ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
    let quick: Vec<_> = [("Today", today), ("Tomorrow", today + Duration::days(1)), ("Next Monday", next_weekday(today, Weekday::Mon, false)), ("In a week", today + Duration::days(7))]
        .into_iter().map(|(l, d)| (l, d, Some(friendly_date(d, today)))).collect();
    let mut picked = chip_grid(ui, id.with("quick"), w, 2, 13.0, current, &quick);
    let (hr, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    ui.painter().text(hr.center(), Align2::CENTER_CENTER, month.format("%B %Y").to_string(), sb(14.0), t.ink);
    for (dir, x) in [(-1, hr.left() + 16.0), (1, hr.right() - 16.0)] {
        let br = Rect::from_center_size(pos2(x, hr.center().y), vec2(30.0, 30.0));
        let resp = ui.interact(br, id.with(("mon", dir)), Sense::click());
        if resp.hovered() { ui.painter().rect_filled(br, 8.0, t.hover); }
        icon(ui.painter(), if dir < 0 { Icon::ChevronLeft } else { Icon::ChevronRight }, br.center(), 14.0, t.ink2);
        if resp.clicked() { month = first_of_month(month + Duration::days(if dir < 0 { -1 } else { 32 })); }
    }
    let (wr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    for (k, n) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() { ui.painter().text(pos2(wr.left() + (k as f32 + 0.5) * cell, wr.center().y), Align2::CENTER_CENTER, *n, md(11.0), t.ink3); }
    let ((gr, _), first) = (ui.allocate_exact_size(vec2(w, 6.0 * (cell - 2.0)), Sense::hover()), week_start(month));
    for k in 0..42 {
        let day = first + Duration::days(k);
        let r = Rect::from_min_size(pos2(gr.left() + (k % 7) as f32 * cell, gr.top() + (k / 7) as f32 * (cell - 2.0)), vec2(cell, cell - 2.0)).shrink(2.0);
        let (resp, in_month, off, is_sel, p) = (ui.interact(r, id.with(("day", k)), Sense::click()), day.month() == month.month(), cal.is_some_and(|c| !c.is_work_day(day)), current == Some(day), ui.painter());
        if is_sel { p.rect_filled(r, 8.0, t.accent); } else if resp.hovered() { p.rect_filled(r, 8.0, t.hover); }
        if day == today && !is_sel { p.rect_stroke(r, 8.0, Stroke::new(1.5, t.accent), StrokeKind::Inside); }
        let col = if is_sel { t.on_accent } else if !in_month { mix(t.ink3, t.surface, 0.4) } else if off { t.ink3 } else { t.ink };
        p.text(r.center(), Align2::CENTER_CENTER, day.day().to_string(), if is_sel || day == today { sb(13.0) } else { rg(13.0) }, col);
        if resp.hovered() { ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
        let tip = if off { format!("{} – a day off", friendly_date(day, today)) } else { friendly_date(day, today) };
        if resp.on_hover_text(tip).clicked() { picked = Some(day); }
    }
    ui.data_mut(|d| d.insert_temp(id, month));
    picked
}

// ---- Date explanations ----
pub fn explain_dates(p: &Project, i: usize, today: NaiveDate) -> Vec<String> {
    let Some(t) = p.tasks.get(i) else { return vec![] };
    let fd = |d: NaiveDateTime| friendly_date(d.date(), today);
    if t.summary { return vec![format!("It's a group of tasks: it runs from the first one inside it ({}) to the last one ({}).", fd(t.start), fd(t.finish))]; }
    let cal = p.task_calendar(t);
    let cr = t.constraint.filter(|_| !matches!(t.constraint_kind(), ConstraintType::Asap | ConstraintType::Alap))
        .filter(|c| c.date() == t.start.date() || c.date() == t.finish.date() || cal.next_start(*c).date() == t.start.date() || cal.prev_end(*c).date() == t.finish.date());
    let mut out = vec![if let Some(a) = t.actual_start { format!("It really started on {}.", fd(a)) }
        else if t.mode == TaskMode::Manual { format!("You put it on {} yourself, so it stays there (scheduled manually).", fd(t.start)) }
        else if let (Some(c), ConstraintType::Snet) = (cr, t.constraint_kind()) {
            if c.date() != t.start.date() && !cal.is_work_day(c.date()) { format!("You picked its start: not before {}, a day off, so it starts on the next working day.", fd(c)) } else { format!("You picked its start: not before {}.", fd(c)) }
        } else if let Some(c) = cr { format!("It's pinned to a date: \"{}\" {}.", t.constraint_kind().label().to_lowercase(), fd(c)) }
        else if let Some(line) = driver_text(p, i, today) { line }
        else if t.constraint_kind() == ConstraintType::Alap { "It's set to start as late as it can without making the project end later.".into() }
        else { format!("Nothing has to happen before it, so it starts when the project starts ({}).", friendly_date(p.start, today)) }];
    if t.is_milestone() { out.push("It's a milestone: a moment, so it takes no time.".into()); } else {
        let note = if (t.finish.date() - t.start.date()).num_days() + 1 > ((t.duration as f64 / p.minutes_per_day.max(1) as f64).ceil() as i64).max(1) { " (weekends and days off don't count)" } else { "" };
        out.push(format!("It takes {}, so it ends on {}{note}.", p.fmt_dur(t.duration), fd(t.finish)));
    }
    if let Some(d) = t.deadline { out.push(if t.deadline_missed() { format!("That's after its deadline of {}!", fd(d)) } else { format!("Its deadline is {}.", fd(d)) }); }
    if t.percent < 100 {
        if t.critical { out.push("If it's late, the whole project ends later.".into()); }
        else if t.slack > 0 { out.push(format!("It can slip by {} without moving the end of the project.", p.fmt_dur(t.slack))); }
    }
    out
}

fn driver_text(p: &Project, i: usize, today: NaiveDate) -> Option<String> {
    let (cal, parents) = (p.task_calendar(&p.tasks[i]), p.parents());
    for ci in std::iter::successors(Some(i), |&k| parents[k]) {
        for l in &p.tasks[ci].preds {
            let Some(pi) = p.index_of_uid(l.pred) else { continue };
            let pt = &p.tasks[pi];
            let anchor = match l.kind { LinkType::FS | LinkType::FF => pt.finish, LinkType::SS | LinkType::SF => pt.start };
            let target = match l.kind { LinkType::FS | LinkType::SS => p.tasks[ci].start, LinkType::FF | LinkType::SF => p.tasks[ci].finish };
            if cal.work_between(cal.add(anchor, l.lag), target).abs() > 1 { continue; }
            let (name, when) = (&pt.name, friendly_date(anchor.date(), today));
            let lag = if l.lag > 0 { format!(", and then waits {}", p.fmt_lag(l.lag).trim_start_matches('+')) } else if l.lag < 0 { format!(", overlapping it by {}", p.fmt_lag(l.lag).trim_start_matches('-')) } else { String::new() };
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

// ---- Recovery slots ----
pub fn recovery_slots() -> Vec<PathBuf> {
    #[cfg(test)] if let Some(d) = tests::RECOVERY_DIR.with_borrow(|d| d.clone()) { return slots_in(&d); }
    prefs_path().and_then(|p| p.parent().map(slots_in)).unwrap_or_default()
}
fn slots_in(dir: &std::path::Path) -> Vec<PathBuf> { (1..=RECOVERY_SLOTS).map(|k| dir.join(if k == 1 { "recovery.plandeck".into() } else { format!("recovery-{k}.plandeck") })).collect() }
fn free_slot(slots: &[PathBuf], keep: Option<&std::path::Path>) -> Option<PathBuf> { slots.iter().find(|s| Some(s.as_path()) != keep && !crate::storage::exists(s)).cloned() }
fn first_copy(slots: &[PathBuf], skip: Option<&std::path::Path>) -> Option<(PathBuf, String)> {
    slots.iter().filter(|s| Some(s.as_path()) != skip && crate::storage::exists(s)).find_map(|s| crate::files::open_any(s).ok().filter(|p| !p.tasks.is_empty()).map(|p| (s.clone(), p.name)))
}

// ---- PlanApp methods ----
impl PlanApp {
    pub fn simple(&self) -> bool { self.prefs.simple }
    pub fn why_dates(&self, i: usize) -> Vec<String> { explain_dates(&self.proj, i, self.today) }
    pub fn apply_quick_add(&mut self, row: usize, q: &QuickAdd) -> Option<String> { apply_quick_add(&mut self.proj, row, q, self.today) }

    pub fn issues(&self) -> Vec<Issue> {
        let p = &self.proj;
        let mut out = if p.cycle_warning { vec![Issue::Loop] } else { vec![] };
        for (i, t) in p.tasks.iter().enumerate().filter(|(_, t)| !t.summary) {
            if t.deadline_missed() { out.push(Issue::Deadline(i)); }
            else if t.percent < 100 && crate::report::finish_day(t.start, t.finish) < self.today { out.push(Issue::Overdue(i)); }
        }
        for r in p.resources.iter().filter(|r| r.overallocated && r.kind == ResKind::Work) {
            let mine: Vec<usize> = (0..p.tasks.len()).filter(|&i| { let t = &p.tasks[i]; !t.summary && t.duration > 0 && t.percent < 100 && t.has_resource(r.uid) }).collect();
            let units = |t: &Task| t.assignments.iter().find(|s| s.res == r.uid).map_or(1.0, |s| s.units);
            'pairs: for (x, &a) in mine.iter().enumerate() {
                for &b in &mine[x + 1..] {
                    let (ta, tb) = (&p.tasks[a], &p.tasks[b]);
                    if ta.start < tb.finish && tb.start < ta.finish && units(ta) + units(tb) > r.max_units + 1e-6 {
                        let (a, b) = if ta.start <= tb.start { (a, b) } else { (b, a) };
                        out.push(Issue::Overbooked { who: r.name.clone(), a, b }); break 'pairs;
                    }
                }
            }
        }
        out
    }

    pub fn do_after(&mut self, pu: u32, su: u32) {
        let p = &self.proj;
        let (Some(ai), Some(bi)) = (p.index_of_uid(pu), p.index_of_uid(su)) else { return };
        if pu == su { return; }
        let (an, bn) = (short_name(&p.tasks[ai].name), short_name(&p.tasks[bi].name));
        if p.creates_cycle(pu, su) { self.status = format!("\"{bn}\" can't wait for \"{an}\": \"{an}\" already waits for it."); return; }
        let mut next = p.clone();
        match next.tasks[bi].preds.iter_mut().find(|l| l.pred == pu) {
            Some(l) if l.kind == LinkType::FS && l.lag >= 0 => {}
            Some(l) => { l.kind = LinkType::FS; l.lag = 0; }
            None => next.tasks[bi].preds.push(crate::model::Link { pred: pu, kind: LinkType::FS, lag: 0 }),
        }
        next.normalize_levels(); next.schedule();
        let (a, b) = (&next.tasks[ai], &next.tasks[bi]);
        if b.start < a.finish {
            let why = if b.actual_start.is_some() || b.percent > 0 { format!("\"{bn}\" has already started") }
                else if b.mode == TaskMode::Manual { format!("\"{bn}\" has dates set by hand") }
                else if b.constraint_type != ConstraintType::Asap { format!("\"{bn}\" has a fixed date (see its details)") }
                else { format!("something else holds \"{bn}\" in place") };
            self.status = format!("Couldn't do \"{bn}\" after \"{an}\": {why}."); return;
        }
        self.checkpoint(); self.proj = next; self.changed(); self.notify_undoable(format!("\"{bn}\" now comes after \"{an}\""));
    }

    pub fn issue_text(&self, is: &Issue) -> String {
        let (p, name) = (&self.proj, |i: usize| self.proj.tasks.get(i).map(|t| t.name.clone()).unwrap_or_default());
        match is {
            Issue::Overdue(i) => format!("\"{}\" should have finished {}.", name(*i), relative_days(crate::report::finish_day(p.tasks[*i].start, p.tasks[*i].finish), self.today)),
            Issue::Deadline(i) => format!("\"{}\" ends after its deadline ({}).", name(*i), p.tasks[*i].deadline.map(|d| friendly_date(d.date(), self.today)).unwrap_or_default()),
            Issue::Overbooked { who, a, b } => format!("{who} has two things at the same time: \"{}\" and \"{}\".", name(*a), name(*b)),
            Issue::Loop => "Some tasks wait for each other in a circle, so their dates can't be right. Remove one of the links.".into(),
        }
    }

    pub fn cell_helper(&mut self, ctx: &Context, cell: Rect, e: &CellEdit) -> Option<CellPick> {
        let (t, is_date, is_dur, rect_id) = (th(), matches!(e.col, Col::Start | Col::Finish), e.col == Col::Duration, Id::new("cell_helper_rect"));
        if !(is_date || is_dur) || e.resource || e.row >= self.proj.tasks.len() { ctx.data_mut(|d| d.remove::<Rect>(rect_id)); return None; }
        let (mut pick, below) = (None, cell.bottom() + 330.0 < ctx.content_rect().bottom());
        let at = if below { cell.left_bottom() + vec2(0.0, 4.0) } else { cell.left_top() - vec2(0.0, 4.0) };
        let (cal, today, mpd, mpw, cur_dur) = (self.proj.task_calendar(&self.proj.tasks[e.row]), self.today, self.proj.minutes_per_day, self.proj.minutes_per_week, self.proj.parse_dur(&e.text));
        let area = Area::new(Id::new("cell_helper")).order(Order::Foreground).fixed_pos(at).pivot(if below { Align2::LEFT_TOP } else { Align2::LEFT_BOTTOM }).constrain(true).show(ctx, |ui| {
            popup_frame(Stroke::new(1.0, t.line), 10, 8, 24, (140, 30)).show(ui, |ui| {
                if is_date {
                    if let Some(d) = date_picker_ui(ui, Id::new(("cell_date", e.row, e.col == Col::Start)), parse_date(&e.text), today, Some(&cal)) { pick = Some(CellPick::Date(d)); }
                } else {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    ui.label(RichText::new("How long does it take?").font(md(12.5)).color(t.ink2));
                    let (w, (r, _)) = (236.0, ui.allocate_exact_size(vec2(236.0, 34.0), Sense::hover()));
                    let (minus, plus) = (Rect::from_min_size(r.min, vec2(44.0, 34.0)), Rect::from_min_size(pos2(r.right() - 44.0, r.top()), vec2(44.0, 34.0)));
                    let mid = Rect::from_min_max(pos2(minus.right() + 6.0, r.top()), pos2(plus.left() - 6.0, r.bottom()));
                    ui.painter().rect(mid, 8.0, t.sunken, Stroke::new(1.0, t.line), StrokeKind::Inside);
                    ui.painter().text(mid.center(), Align2::CENTER_CENTER, cur_dur.map(|m| self.proj.fmt_dur(m)).unwrap_or_else(|| "?".into()), sb(14.0), t.ink);
                    for (br, sign, id, sym, tip) in [(minus, -1i64, "minus", "−", "One day shorter"), (plus, 1, "plus", "+", "One day longer")] {
                        let resp = ui.interact(br, Id::new(("dur_step", id)), Sense::click());
                        ui.painter().rect(br, 8.0, if resp.hovered() { t.hover } else { t.surface }, Stroke::new(1.0, t.line_strong), StrokeKind::Inside);
                        ui.painter().text(br.center(), Align2::CENTER_CENTER, sym, sb(18.0), t.ink);
                        if resp.on_hover_text(tip).clicked() { pick = Some(CellPick::Duration(day_step(cur_dur.unwrap_or(0), sign, mpd))); }
                    }
                    let chips = [("1 day", mpd, None), ("2 days", 2 * mpd, None), ("3 days", 3 * mpd, None), ("1 week", mpw, None), ("2 weeks", 2 * mpw, None), ("Milestone", 0, Some("A moment with no length, like \"Party time!\"".into()))];
                    if let Some(m) = chip_grid(ui, Id::new("dur_chip"), w, 3, 12.5, cur_dur, &chips) { pick = Some(CellPick::Duration(m)); }
                    ui.label(RichText::new("Or type it: 3d, 2w, 4h").font(rg(11.5)).color(t.ink3));
                }
            });
        });
        ctx.data_mut(|d| d.insert_temp(rect_id, area.response.rect));
        pick
    }

    pub fn pointer_on_cell_helper(&self, ctx: &Context) -> bool {
        matches!((ctx.data(|d| d.get_temp::<Rect>(Id::new("cell_helper_rect"))), ctx.pointer_latest_pos()), (Some(r), Some(p)) if r.expand(4.0).contains(p))
    }

    pub fn celebrate(&mut self, ctx: &Context, big: bool) {
        if self.shot.is_some() { return; }
        let s = ctx.content_rect();
        self.confetti = Some(Confetti { at: ctx.input(|i| i.time), origin: if big { pos2(s.center().x, s.bottom() + 10.0) } else { ctx.pointer_latest_pos().unwrap_or(s.center()) }, big });
    }

    pub fn draw_confetti(&mut self, ctx: &Context) {
        let Some(c) = &self.confetti else { return };
        let (age, life) = ((ctx.input(|i| i.time) - c.at) as f32, if c.big { 2.8 } else { 1.5 });
        if age > life { self.confetti = None; return; }
        ctx.request_repaint();
        let (p, n, fade, a0, a1) = (ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("confetti"))), if c.big { 180 } else { 60 }, ((life - age) / 0.5).clamp(0.0, 1.0), if c.big { -150.0 } else { -160.0 }, if c.big { -30.0 } else { -20.0 });
        for k in 0..n {
            let (ang, speed, tt) = ((a0 + (a1 - a0) * hash01(k, 1)).to_radians(), if c.big { 700.0 + 600.0 * hash01(k, 2) } else { 260.0 + 340.0 * hash01(k, 2) }, (age - hash01(k, 7) * if c.big { 0.5 } else { 0.08 }).max(0.0));
            let pos = c.origin + vec2(ang.cos() * speed * tt + (tt * 6.0 + k as f32).sin() * 12.0, ang.sin() * speed * tt + 450.0 * tt * tt);
            let (s, (sn, cs), col) = (3.0 + 4.0 * hash01(k, 3), (tt * (4.0 + 8.0 * hash01(k, 4)) + k as f32).sin_cos(), phase((hash01(k, 5) * 8.0) as usize).gamma_multiply(fade));
            let pt = |x: f32, y: f32| pos + vec2(x * cs - y * sn, x * sn + y * cs);
            p.add(Shape::convex_polygon(vec![pt(-s, -s * 0.5), pt(s, -s * 0.5), pt(s, s * 0.5), pt(-s, s * 0.5)], col, Stroke::NONE));
        }
    }

    pub fn draw_tips(&mut self, ctx: &Context) {
        if self.prefs.tips_done || self.shot.is_some() || self.dialog.is_some() || self.palette.is_some() || self.show_welcome() { return; }
        while self.tip_step < TIPS.len() && !self.anchors.contains_key(TIPS[self.tip_step].0) { self.tip_step += 1; }
        if self.tip_step >= TIPS.len() { self.prefs.tips_done = true; self.save_prefs(); return; }
        let ((key, title, text), t) = (TIPS[self.tip_step], th());
        let (anchor, pulse) = (self.anchors[key], (ctx.input(|i| i.time) as f32 * 3.0).sin() * 0.5 + 0.5);
        ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("tip_ring"))).rect_stroke(anchor.expand(3.0 + 2.0 * pulse), 10.0, Stroke::new(2.0, t.accent.gamma_multiply(0.5 + 0.5 * pulse)), StrokeKind::Outside);
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        let (mut next, mut skip, last, step) = (false, false, self.tip_step + 1 == TIPS.len(), self.tip_step);
        let r = Area::new(Id::new("tip_bubble")).order(Order::Foreground).fixed_pos(pos2(anchor.right() + 16.0, anchor.center().y - 26.0)).constrain(true).show(ctx, |ui| {
            popup_frame(Stroke::new(1.5, t.accent), 14, 10, 30, (150, 40)).show(ui, |ui| {
                ui.set_width(290.0); ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).font(sb(15.0)).color(t.ink));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.label(RichText::new(format!("{} of {}", step + 1, TIPS.len())).font(md(11.5)).color(t.ink3)); });
                });
                ui.label(RichText::new(text).font(rg(13.5)).color(t.ink2));
                ui.horizontal(|ui| {
                    if ui.add(Button::new(RichText::new(if last { "Got it" } else { "Next" }).font(md(13.5)).color(t.on_accent)).fill(t.accent).stroke(Stroke::NONE).min_size(vec2(76.0, 30.0))).clicked() { next = true; }
                    if !last && ui.add(Button::new(RichText::new("Skip tips").font(md(13.0)).color(t.ink2)).frame(false)).clicked() { skip = true; }
                });
            });
        }).response.rect;
        if r.left() > anchor.right() {
            let ay = anchor.center().y.clamp(r.top() + 14.0, r.bottom() - 14.0);
            ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("tip_arrow"))).add(Shape::convex_polygon(vec![pos2(r.left() + 1.0, ay - 8.0), pos2(r.left() - 8.0, ay), pos2(r.left() + 1.0, ay + 8.0)], t.accent, Stroke::NONE));
        }
        if next { self.tip_step += 1; }
        if skip || (next && self.tip_step >= TIPS.len()) { self.prefs.tips_done = true; self.save_prefs(); }
    }

    pub fn show_welcome(&self) -> bool { self.proj.tasks.is_empty() && self.path.is_none() && !self.welcome_hidden && matches!(self.view, View::Grid | View::Board | View::Gantt | View::Calendar) }

    pub fn welcome_view(&mut self, ui: &mut Ui) {
        let (t, full) = (th(), ui.available_rect_before_wrap());
        ui.allocate_rect(full, Sense::hover());
        let (p, narrow) = (ui.painter_at(full), full.width() < 560.0);
        p.rect_filled(full, 0.0, t.surface);
        let maxw = 860.0f32.min(full.width() - if narrow { 24.0 } else { 48.0 });
        let left = full.center().x - maxw / 2.0;
        if ui.rect_contains_pointer(full) && self.dialog.is_none() && self.menu.is_none() && self.palette.is_none() { self.welcome_scroll -= ui.input(|i| i.smooth_scroll_delta.y); }
        self.welcome_scroll = self.welcome_scroll.max(0.0);
        let top = full.top() + (full.height() * 0.07).clamp(if narrow { 16.0 } else { 24.0 }, 70.0) - self.welcome_scroll;
        let mut y = top;
        let centered = |text: &str, font: FontId, color: Color32, top: f32| -> f32 {
            let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, maxw); job.halign = Align::Center;
            let g = p.layout_job(job); let h = g.size().y; p.galley(pos2(full.center().x, top), g, color); h
        };
        if let Some(name) = self.recovery_name.clone() {
            let text = format!("You have an unsaved plan from last time: \"{name}\"");
            let msg = if narrow { p.layout(text, md(14.0), t.accent_ink, maxw - 64.0) } else { trunc(&p, &text, md(14.0), t.accent_ink, maxw - 260.0) };
            let br = Rect::from_min_size(pos2(left, y), vec2(maxw, if narrow { msg.size().y + 76.0 } else { 58.0 }));
            p.rect(br, 12.0, t.accent_soft, Stroke::new(1.0, mix(t.accent, t.surface, 0.5)), StrokeKind::Inside);
            let (iy, by, cx, xx) = if narrow { (br.top() + 25.0, br.bottom() - 48.0, br.right() - 138.0, br.right() - 180.0) } else { (br.center().y, br.center().y - 17.0, br.right() - 186.0, br.right() - 50.0) };
            icon(&p, Icon::Undo, pos2(br.left() + 26.0, iy), 17.0, t.accent);
            if narrow { p.galley(pos2(br.left() + 48.0, br.top() + 16.0), msg, t.accent_ink); } else { put(&p, pos2(br.left() + 48.0, iy), msg, t.accent_ink); }
            if draw_button(ui, Rect::from_min_size(pos2(cx, by), vec2(124.0, 34.0)), Id::new("recover_go"), Btn::Primary, None, "Continue it", true, false).clicked() { self.actions.push(Action::RestoreRecovery); }
            if draw_button(ui, Rect::from_min_size(pos2(xx, by), vec2(34.0, 34.0)), Id::new("recover_x"), Btn::Ghost, Some(Icon::Close), "", true, false).on_hover_text("Throw it away").clicked() { self.actions.push(Action::DiscardRecovery); }
            y = br.bottom() + if narrow { 20.0 } else { 26.0 };
        }
        y += centered("What do you want to plan?", display(if narrow { 24.0 } else { 30.0 }), t.ink, y) + 8.0;
        y += centered("Start from an example or from an empty plan. You can change everything later.", rg(if narrow { 14.0 } else { 15.0 }), t.ink2, y) + if narrow { 20.0 } else { 26.0 };
        let mut cards = vec![("blank", Icon::Plus, "Start from scratch", "An empty plan. Type your first task and go.", Action::StartBlank)];
        cards.extend(crate::templates::TEMPLATES.iter().map(|tp| (tp.id, tp.icon, tp.name, tp.blurb, Action::LoadTemplate(tp.id))));
        cards.push(("sample", Icon::Layers, "Office move", "A bigger example with people and progress", Action::LoadSample));
        let (n_cards, gap, cols, ch) = (cards.len(), 14.0, if maxw >= 760.0 { 3 } else if maxw >= 500.0 { 2 } else { 1 }, if narrow { 84.0 } else { 96.0 });
        let cw = (maxw - gap * (cols as f32 - 1.0)) / cols as f32;
        for (k, (id, ic, name, blurb, act)) in cards.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(left + (k % cols) as f32 * (cw + gap), y + (k / cols) as f32 * (ch + gap)), vec2(cw, ch));
            let resp = ui.interact(r, Id::new(("welcome_card", id)), Sense::click());
            let (hov, first) = (resp.hovered(), k == 0);
            shadow(&p, r, 12.0, if hov { 16 } else { 6 }, if hov { 4 } else { 1 });
            p.rect(r, 12.0, if hov { t.raised } else { t.surface }, Stroke::new(if hov || first { 1.5 } else { 1.0 }, if hov || first { t.accent } else { t.line }), StrokeKind::Inside);
            let (col, ic_c) = (if first { t.accent } else { phase(k) }, pos2(r.left() + 34.0, r.center().y));
            p.circle_filled(ic_c, 20.0, mix(t.surface, col, if t.dark { 0.25 } else { 0.14 })); icon(&p, ic, ic_c, 18.0, col);
            let (tg, bg) = (trunc(&p, name, sb(15.5), t.ink, cw - 86.0), p.layout(blurb.into(), rg(12.5), t.ink2, cw - 86.0));
            let ctop = r.center().y - (tg.size().y + 4.0 + bg.size().y.min(36.0)) / 2.0;
            let by = ctop + tg.size().y + 4.0;
            p.galley(pos2(r.left() + 66.0, ctop), tg, t.ink);
            p.with_clip_rect(Rect::from_min_size(pos2(r.left() + 66.0, by), vec2(cw - 80.0, 36.0))).galley(pos2(r.left() + 66.0, by), bg, t.ink2);
            if hov { ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
            if resp.clicked() { self.actions.push(act); }
        }
        y += n_cards.div_ceil(cols) as f32 * (ch + gap) + 14.0;
        let or = Rect::from_min_size(pos2(full.center().x - 110.0, y), vec2(220.0, 38.0));
        if draw_button(ui, or, Id::new("welcome_open"), Btn::Outline, Some(Icon::Folder), "Open a project file…", true, false)
            .on_hover_text("Microsoft Project (.mpp, .mpt, .xml, .mpx), a task list (.csv, .tsv) or PlanDeck files").clicked() { self.actions.push(Action::Open); }
        y = or.bottom() + 14.0;
        let recent = self.recent_files();
        if !recent.is_empty() {
            p.text(pos2(full.center().x, y + 8.0), Align2::CENTER_CENTER, "Recent", md(12.0), t.ink3); y += 22.0;
            for path in recent.into_iter().take(4) {
                let g = p.layout_no_wrap(path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), md(13.5), t.accent_ink);
                let r = Rect::from_center_size(pos2(full.center().x, y + 12.0), g.size() + vec2(16.0, 8.0));
                let resp = ui.interact(r, Id::new(("welcome_recent", path.to_string_lossy().to_string())), Sense::click());
                if resp.hovered() { p.rect_filled(r, 6.0, t.hover); ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
                p.galley(r.min + vec2(8.0, 4.0), g, t.accent_ink);
                if resp.on_hover_text(path.to_string_lossy()).clicked() { self.actions.push(Action::OpenPath(path.clone())); }
                y += 28.0;
            }
        }
        self.welcome_scroll = self.welcome_scroll.min((y + 20.0 - top - full.height()).max(0.0));
    }

    pub fn refresh_today(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if self.shot.is_some() || now - self.today_at < 60.0 { return; }
        self.today_at = now;
        let day = chrono::Local::now().date_naive();
        if day != self.today { self.today = day; ctx.request_repaint(); }
    }

    // ---- Recovery ----
    pub fn recovery_tick(&mut self, ctx: &Context) {
        if self.shot.is_some() || self.path.is_some() || !self.dirty || self.proj.tasks.is_empty() { return; }
        let now = ctx.input(|i| i.time);
        if now - self.recovery_at < 15.0 { ctx.request_repaint_after(std::time::Duration::from_secs(15)); return; }
        self.recovery_at = now; self.write_recovery();
    }
    pub fn write_recovery(&mut self) -> bool { self.path.is_none() && self.write_copy() }
    pub fn write_copy(&mut self) -> bool {
        if self.shot.is_some() || self.proj.tasks.is_empty() { return false; }
        let Some(slot) = self.recovery_slot.clone().or_else(|| free_slot(&recovery_slots(), self.recovery_pending.as_deref())) else { return false };
        if let Some(dir) = slot.parent() { crate::storage::create_dir_all(dir); }
        let ok = crate::files::save_native(&self.proj, &slot).is_ok();
        if ok { self.recovery_slot = Some(slot); }
        ok
    }
    pub fn quit_quietly(&mut self) -> bool {
        if self.shot.is_some() { return true; }
        if self.path.is_none() { return self.proj.tasks.is_empty() || self.write_recovery(); }
        self.prefs.autosaves() && self.path.clone().is_some_and(|p| self.save_to(p))
    }
    pub fn quit_or_ask(&mut self) -> bool {
        self.dialog = None;
        if self.quit_quietly() { return true; }
        let why = match self.dialog.take() { Some(crate::dialogs::Dialog::Message { title, text }) => Some(format!("{title}: {text}")), _ => None };
        self.dialog = Some(crate::dialogs::Dialog::ConfirmDiscard { then: Action::Quit, why }); false
    }
    pub fn clear_recovery(&mut self) { if self.shot.is_none() { if let Some(rp) = self.recovery_slot.take() { crate::storage::remove(&rp); } } }
    pub fn find_recovery(&mut self) { (self.recovery_pending, self.recovery_name) = first_copy(&recovery_slots(), self.recovery_slot.as_deref()).map(|(p, n)| (Some(p), Some(n))).unwrap_or_default(); }
    pub fn discard_recovery(&mut self) { if let Some(rp) = self.recovery_pending.take() { crate::storage::remove(&rp); } self.find_recovery(); }
    pub fn restore_recovery(&mut self) {
        let Some(rp) = self.recovery_pending.clone() else { return };
        match crate::files::open_any(&rp) {
            Ok(mut p) => {
                p.schedule(); self.proj = p; self.apply_column_prefs();
                (self.path, self.mpp_base, self.dirty) = (None, None, true);
                self.undo.clear(); self.redo.clear();
                self.sel = if self.proj.tasks.is_empty() { vec![] } else { vec![0] };
                self.reset_view_for_project(); (self.recovery_pending, self.recovery_slot) = (None, None);
                if self.write_recovery() { crate::storage::remove(&rp); } else { self.recovery_slot = Some(rp); }
                self.find_recovery();
                self.status = "Picked up where you left off. Save it to keep it as a file.".into();
            }
            Err(e) => { self.recovery_pending = None; self.find_recovery(); self.status = format!("Couldn't read the unsaved plan: {e}"); }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    thread_local! { pub static RECOVERY_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) }; }

    fn plan(day: u32, names: &[&str]) -> Project {
        let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 12, day).unwrap());
        for (k, n) in names.iter().enumerate() { let mut t = Task::new(k as u32 + 1, n, p.minutes_per_day); t.level = 1; p.tasks.push(t); }
        p.next_uid = names.len() as u32 + 1; p
    }
    fn proj() -> Project {
        let mut p = plan(4, &["Buy flour", "Pick a date and a place", "Make the guest list"]);
        let uid = p.alloc_res_uid(); p.resources.push(Resource::new(uid, "Sam Rivera")); p.schedule(); p
    }
    pub(crate) fn test_app(mut p: Project) -> PlanApp {
        p.schedule();
        let mut app = crate::chart::test_app_in(&egui::Context::default(), p);
        (app.prefs, app.shot) = (Prefs::default(), Some(crate::app::Screenshot { path: std::env::temp_dir().join("plandeck-test-unused.png"), frames: 0, requested: false })); app
    }
    pub(crate) fn two_at_once() -> Project { plan(7, &["Paint", "Sand"]) }
    fn with_recovery_dir(tag: &str, f: impl FnOnce(&std::path::Path)) {
        let dir = std::env::temp_dir().join(format!("plandeck-{tag}-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        RECOVERY_DIR.set(Some(dir.clone())); f(&dir);
        RECOVERY_DIR.set(None); let _ = std::fs::remove_dir_all(&dir);
    }

    #[test] fn sentence_with_everything() {
        let (p, today) = (proj(), NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let q = parse_quick_add(&p, "Bake cake 2 days after Buy flour @Sam", today, None);
        assert_eq!((q.name.as_str(), q.duration, q.after, q.people), ("Bake cake", Some(2 * p.minutes_per_day), vec![0], vec!["Sam Rivera".into()]));
    }
    #[test] fn plain_names_stay_names() {
        let (p, today) = (proj(), NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        for name in ["Work on my résumé", "Water plants once a week", "Pay rent once a month", "Plan for tomorrow", "Prepare for next week", "Work on 2026-11-30 outage report"] {
            let q = parse_quick_add(&p, name, today, None); assert_eq!((q.name.as_str(), q.duration, q.start), (name, None, None), "{name}");
        }
    }
    #[test] fn ordinary_words_are_not_commands() {
        let mut p = proj();
        let mut t = Task::new(4, "Plan the party", p.minutes_per_day); t.level = 1; p.tasks.push(t); p.next_uid = 5;
        let uid = p.alloc_res_uid(); p.resources.push(Resource::new(uid, "Alex Kim"));
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        for name in ["Clean up after the party", "Buy present for Alex", "Print in 3d", "Meet after 3", "Print 3D"] {
            assert_eq!(parse_quick_add(&p, name, today, None), QuickAdd { name: name.into(), ..Default::default() }, "{name}");
        }
        let q = parse_quick_add(&p, "Call Sam @5pm", today, None); assert_eq!((q.name.as_str(), q.people.len()), ("Call Sam @5pm", 0));
        for (input, exp_name, exp_after, exp_people) in [("Clean up after Plan the party, Alex", "Clean up", vec![3], vec!["Alex Kim".to_string()]), ("Invite people after #3", "Invite people", vec![2], vec![]), ("Send invites after Make the guest", "Send invites", vec![2], vec![])] {
            let q = parse_quick_add(&p, input, today, None); assert_eq!((q.name.as_str(), q.after, q.people), (exp_name, exp_after, exp_people), "{input}");
        }
    }
    #[test] fn typed_year_is_kept() {
        let (p, today) = (proj(), NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        for (s, exp) in [("Party on 1/2/3", parse_date("1/2/3")), ("Party on 7 Feb", NaiveDate::from_ymd_opt(2027, 2, 7)), ("Party on 7 Dec", NaiveDate::from_ymd_opt(2026, 12, 7))] {
            assert_eq!(parse_quick_add(&p, s, today, None).start, exp, "{s}");
        }
    }
    #[test] fn a_day_more_or_less() {
        let d = 480;
        for (b, s, e) in [(240, 1, 240 + d), (240, -1, 240), (3 * d, -1, 2 * d), (d, -1, d), (d + 240, -1, d), (0, -1, 0), (0, 1, d)] { assert_eq!(day_step(b, s, d), e); }
    }
    #[test] fn finished_work_is_not_a_clash() {
        let mut p = two_at_once(); let (sam, dur) = (p.alloc_res_uid(), p.minutes_per_day);
        p.resources.push(Resource::new(sam, "Sam Rivera"));
        for t in &mut p.tasks { t.assignments.push(crate::model::Assignment::new(sam, 1.0, dur)); }
        let mut app = test_app(p);
        let clashes = |app: &PlanApp| app.issues().iter().filter(|i| matches!(i, Issue::Overbooked { .. })).count();
        assert_eq!(clashes(&app), 1);
        app.proj.set_percent(0, 100); app.proj.schedule();
        assert!(app.proj.resources[0].overallocated && clashes(&app) == 0);
    }
    #[test] fn do_after_pulls_tasks_apart_or_says_why() {
        let mut app = test_app(two_at_once()); app.do_after(1, 2);
        assert!(app.proj.tasks[1].preds.len() == 1 && app.proj.tasks[1].start >= app.proj.tasks[0].finish && app.undo.len() == 1);
        let mut p = two_at_once(); p.tasks[1].preds.push(crate::model::Link { pred: 1, kind: LinkType::SS, lag: 0 });
        let mut app = test_app(p); app.do_after(1, 2);
        assert!(app.proj.tasks[1].preds.len() == 1 && app.proj.tasks[1].preds[0].kind == LinkType::FS && app.proj.tasks[1].start >= app.proj.tasks[0].finish);
        let mut p = two_at_once(); p.tasks[1].percent = 30; p.schedule(); p.tasks[1].actual_start = Some(p.tasks[1].start);
        let mut app = test_app(p); app.do_after(1, 2);
        assert!(app.proj.tasks[1].preds.is_empty() && app.undo.is_empty() && app.status.contains("already started"), "{}", app.status);
    }
    #[test] fn link_without_new_links_changes_nothing() {
        let mut p = two_at_once(); p.tasks[1].preds.push(crate::model::Link { pred: 1, kind: LinkType::FS, lag: 0 });
        let mut app = test_app(p); (app.dirty, app.sel) = (false, vec![0, 1]);
        app.apply(Action::Link, &egui::Context::default()); assert!(app.undo.is_empty() && !app.dirty);
    }
    #[test] fn undo_stops_drags_and_old_rows_are_dropped() {
        let (mut app, ctx) = (test_app(two_at_once()), egui::Context::default());
        app.checkpoint(); app.proj.tasks.truncate(1); app.changed();
        app.board_drag = Some(1); app.drag = Some(BarDrag { row: 1, kind: DragKind::Move, origin: Pos2::ZERO, cur: Pos2::ZERO });
        app.apply(Action::Undo, &ctx); assert!(app.board_drag.is_none() && app.drag.is_none());
        app.apply(Action::Undo, &ctx); app.proj.tasks.truncate(1); app.sel = vec![1];
        app.apply(Action::Percent(100), &ctx); assert!(app.undo.is_empty());
    }
    #[test] fn arrow_keys_follow_the_grid_order() {
        let mut app = test_app(two_at_once());
        (app.view, app.prefs.grid_group, app.prefs.grid_sort) = (View::Grid, GridGroup::None, vec![GridSort { col: "name".into(), desc: false }]);
        assert_eq!(app.nav_rows(), vec![0, 1]);
        app.prefs.grid_sort[0].desc = true; assert_eq!(app.nav_rows(), vec![1, 0]);
        app.view = View::Gantt; assert_eq!(app.nav_rows(), vec![0, 1]);
    }
    #[test] fn copies_of_unsaved_work_dont_clobber_each_other() {
        with_recovery_dir("recovery", |dir| {
            let (slots, mut old) = (slots_in(dir), two_at_once());
            old.name = "Old plan".into(); crate::files::save_native(&old, &slots[0]).unwrap();
            let mut app = test_app(proj()); app.shot = None; app.find_recovery();
            assert_eq!((app.recovery_pending.as_ref(), app.recovery_name.as_deref()), (Some(&slots[0]), Some("Old plan")));
            app.dirty = true; assert!(app.write_recovery() && app.recovery_slot.as_ref() == Some(&slots[1]));
            app.clear_recovery(); assert!(!slots[1].exists() && slots[0].exists());
            assert!(app.write_recovery()); app.restore_recovery();
            assert!(app.proj.name == "Old plan" && !slots[0].exists() && app.recovery_slot.as_ref().is_some_and(|s| s != &slots[0] && s.exists()));
            assert_eq!(app.recovery_pending.as_ref(), Some(&slots[1]));
            for s in &slots { crate::files::save_native(&old, s).unwrap(); }
            let mut app = test_app(proj()); app.shot = None; app.find_recovery(); app.dirty = true;
            assert!(!app.write_recovery() && !app.quit_quietly());
        });
    }
    #[test] fn a_bug_in_a_frame_keeps_the_work_and_goes_on() {
        with_recovery_dir("bug", |dir| {
            let (ctx, mut frame) = (egui::Context::default(), eframe::Frame::_new_kittest());
            let mut app = crate::chart::test_app_in(&ctx, proj());
            (app.path, app.proj.tasks[0].name, app.dirty) = (Some(dir.join("plan.plandeck")), "Changed".into(), true);
            let mut run = |app: &mut PlanApp, t: f64| {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))), time: Some(t), ..Default::default() };
                ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame)).textures_delta.clear();
            };
            run(&mut app, 1.0); app.bug_next_frame = true; run(&mut app, 2.0);
            match &app.dialog {
                Some(crate::dialogs::Dialog::Message { title, text }) => assert!(title == "Something went wrong" && text.contains("on purpose") && text.contains("copy"), "{text}"),
                _ => panic!("no message"),
            }
            let copy = app.recovery_slot.clone().expect("a copy of the plan");
            assert_eq!(crate::files::open_any(&copy).unwrap().tasks[0].name, "Changed");
            run(&mut app, 3.0); run(&mut app, 4.0); assert!(app.dirty && app.proj.tasks[0].name == "Changed");
            app.bug_next_frame = true;
            assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut app, 5.0))).is_err() && copy.exists());
        });
    }
}
