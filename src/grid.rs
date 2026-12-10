//! Grid view (task list with people, dependencies and due dates) and Board view (cards by progress).

use crate::{app::*, gantt::{diamond, scrollbar, CellLook}, icons::Icon, model::Project, modern::*};
use chrono::{NaiveDate, NaiveDateTime};
use egui::*;
use std::collections::{HashMap, HashSet};

pub const G_ROW_H: f32 = 40.0;
pub const G_HEAD_H: f32 = 44.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GCol { Num, Check, Name, Assigned, Depends, Duration, Effort, Remaining, Start, Finish, Pct, Custom(u8) }

// (col, key, width, edit_col, title, simple_title, ms_project_name)
const GCOL_SPEC: &[(GCol, &str, f32, Option<Col>, &str, &str, &str)] = &[
    (GCol::Num, "num", 44.0, None, "", "", ""),
    (GCol::Check, "check", 40.0, None, "", "", ""),
    (GCol::Name, "name", 300.0, Some(Col::Name), "Name", "Name", ""),
    (GCol::Assigned, "assigned", 180.0, Some(Col::Res), "Assigned to", "Who", "Resource Names"),
    (GCol::Depends, "depends", 180.0, Some(Col::Pred), "Depends on (before)", "Comes after", "Predecessors"),
    (GCol::Duration, "duration", 92.0, Some(Col::Duration), "Duration", "Length", "Duration"),
    (GCol::Effort, "effort", 104.0, None, "Effort", "Effort", "Work"),
    (GCol::Remaining, "remaining", 148.0, None, "Effort remaining", "Effort remaining", "Remaining Work"),
    (GCol::Start, "start", 112.0, Some(Col::Start), "Start", "Start", "Start"),
    (GCol::Finish, "finish", 122.0, Some(Col::Finish), "Finish", "Finish", "Finish"),
    (GCol::Pct, "pct", 118.0, Some(Col::Pct), "% complete", "Done", "% Complete"),
];

impl GCol {
    fn spec(self) -> Option<&'static (GCol, &'static str, f32, Option<Col>, &'static str, &'static str, &'static str)> { GCOL_SPEC.iter().find(|s| s.0 == self) }
    pub fn key(self) -> String { match self { GCol::Custom(k) => format!("custom:{k}"), _ => self.spec().map_or("", |s| s.1).into() } }
    pub fn from_key(s: &str) -> Option<GCol> {
        GCOL_SPEC.iter().find(|x| x.1 == s && !matches!(x.0, GCol::Num | GCol::Check)).map(|x| x.0)
            .or_else(|| s.strip_prefix("custom:")?.parse().ok().map(GCol::Custom))
    }
    pub fn movable(self) -> bool { !matches!(self, GCol::Num | GCol::Check | GCol::Name) }
    fn right(self) -> bool { matches!(self, GCol::Duration | GCol::Effort | GCol::Remaining | GCol::Pct | GCol::Custom(_)) }
    fn width(self) -> f32 { self.spec().map_or(170.0, |s| s.2) }
    fn edit_col(self) -> Option<Col> { match self { GCol::Custom(k) => Some(Col::Custom(k)), _ => self.spec().and_then(|s| s.3) } }
}

pub fn us_date(d: NaiveDateTime) -> String { d.format("%-m/%-d/%Y").to_string() }
fn hours(h: f64) -> String {
    if h <= 0.0 { return String::new(); }
    let s = if (h - h.round()).abs() < 0.05 { format!("{}", h.round() as i64) } else { format!("{h:.1}") };
    format!("{s} {}", if s == "1" { "hour" } else { "hours" })
}

/// Due-date highlight: late (red), today or within a week (yellow).
pub fn due_state(finish: NaiveDateTime, percent: u8, today: NaiveDate) -> Option<(Color32, bool)> {
    if percent >= 100 { return None; }
    let f = finish.date();
    if f < today { Some((th().danger_soft, false)) } else if f == today { Some((th().warn_soft, true)) }
    else if (f - today).num_days() <= 7 { Some((th().warn_soft, false)) } else { None }
}

/// A row the Grid paints: a task, or a heading for a group.
#[derive(Clone, Debug)]
pub enum GridRow { Task(usize), Group { key: String, title: String, color: Color32, count: usize, done: usize } }

/// Whether task `i` matches the search text (name, people, notes or custom fields).
pub fn task_matches_text(p: &Project, i: usize, filter: &str) -> bool {
    let q = filter.trim().to_lowercase();
    if q.is_empty() { return true; }
    let t = &p.tasks[i];
    t.name.to_lowercase().contains(&q) || p.resource_names(t).to_lowercase().contains(&q)
        || t.notes.to_lowercase().contains(&q) || (0..p.custom_fields.len()).any(|k| p.custom_value(i, k).to_lowercase().contains(&q))
}

/// Whether task `i` passes the Grid's status, due, person and "show only" filters.
pub fn filter_matches(p: &Project, f: &GridFilter, i: usize, today: NaiveDate) -> bool {
    let Some(t) = p.tasks.get(i) else { return false };
    let status_ok = f.status.is_none_or(|s| match s { TaskProgress::NotStarted => t.percent == 0, TaskProgress::InProgress => t.percent > 0 && t.percent < 100, TaskProgress::Done => t.percent >= 100 });
    let due_ok = f.due.is_none_or(|due| {
        if t.percent >= 100 { return false; } // "Due" means outstanding work.
        let (fin, days) = (t.finish.date(), (t.finish.date() - today).num_days());
        match due { DueRange::Overdue => fin < today, DueRange::Today => fin == today, DueRange::Week => (0..=7).contains(&days), DueRange::Month => (0..=30).contains(&days) }
    });
    let person_ok = f.person.as_ref().is_none_or(|person| match person {
        PersonPick::Nobody => t.assignments.is_empty(),
        PersonPick::Person(name) => t.assignments.iter().any(|a| p.res_by_uid(a.res).is_some_and(|r| r.name.eq_ignore_ascii_case(name))),
    });
    status_ok && due_ok && person_ok && (!f.critical || t.critical) && (!f.milestone || t.is_milestone()) && (!f.notes || !t.notes.trim().is_empty())
}

/// The task rows the outline (and the Gantt) show: matching tasks plus their summary parents, with collapsed summaries folded away.
pub fn visible_task_rows(p: &Project, filter: &str, f: &GridFilter, hide_done: bool, today: NaiveDate) -> Vec<usize> {
    let (filtering, hide_done, n) = (!filter.trim().is_empty() || !f.is_empty(), hide_done && f.status != Some(TaskProgress::Done), p.tasks.len());
    let keep = (filtering || hide_done).then(|| {
        let (parents, mut keep) = (p.parents(), vec![false; n]);
        for i in 0..n {
            let filter_ok = f.is_empty() || (!p.tasks[i].summary && filter_matches(p, f, i, today));
            if task_matches_text(p, i, filter) && filter_ok && !(hide_done && p.tasks[i].percent >= 100) {
                keep[i] = true;
                let mut j = parents[i];
                while let Some(k) = j { keep[k] = true; j = parents[k]; }
            }
        }
        keep
    });
    if filtering { let keep = keep.unwrap(); return (0..n).filter(|&i| keep[i]).collect(); }
    let (mut out, mut hide_below) = (vec![], None::<u32>);
    for (i, t) in p.tasks.iter().enumerate() {
        if let Some(l) = hide_below { if t.level > l { continue; } hide_below = None; }
        if keep.as_ref().is_some_and(|k| !k[i]) { continue; }
        out.push(i);
        if t.collapsed && i + 1 < n && p.tasks[i + 1].level > t.level { hide_below = Some(t.level); }
    }
    out
}

/// Colour of each task's top-level group, so a phase reads as one colour everywhere.
pub fn phase_colors_for(p: &Project) -> Vec<Color32> {
    let (mut k, mut started, top) = (0usize, false, p.tasks.iter().map(|t| t.level).min().unwrap_or(1));
    p.tasks.iter().map(|t| { if t.level == top { if started { k += 1; } started = true; } phase(k) }).collect()
}

/// Resolve a saved column key (including `custom:<name>`) against a project.
pub fn grid_col_from_key(p: &Project, key: &str) -> Option<GCol> {
    if let Some(name) = key.strip_prefix("custom:") {
        if let Some(k) = p.custom_fields.iter().position(|f| f.name == name) { return Some(GCol::Custom(k as u8)); }
    }
    GCol::from_key(key).filter(|c| !matches!(c, GCol::Custom(k) if (*k as usize) >= p.custom_fields.len()))
}

enum SortKey { Missing, Text(String), Num(f64), Date(NaiveDateTime) }
impl SortKey {
    fn order(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self, other) {
            (Self::Missing, Self::Missing) => Ordering::Equal, (Self::Missing, _) => Ordering::Greater, (_, Self::Missing) => Ordering::Less,
            (Self::Text(a), Self::Text(b)) => a.cmp(b), (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::Num(a), Self::Num(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal), _ => Ordering::Equal,
        }
    }
}

fn sort_key(p: &Project, i: usize, c: GCol, roll: &[(f64, f64)], rows: &HashMap<u32, usize>) -> SortKey {
    let t = &p.tasks[i];
    match c {
        GCol::Name => SortKey::Text(t.name.to_lowercase()),
        GCol::Assigned => t.resource_uids().next().and_then(|u| p.res_by_uid(u)).map_or(SortKey::Missing, |r| SortKey::Text(r.name.to_lowercase())),
        GCol::Depends => t.preds.first().and_then(|l| rows.get(&l.pred)).map_or(SortKey::Missing, |r| SortKey::Num((r + 1) as f64)),
        GCol::Duration => SortKey::Num(t.duration as f64), GCol::Pct => SortKey::Num(t.percent as f64),
        GCol::Effort => SortKey::Num(roll.get(i).map_or(0.0, |r| r.1)),
        GCol::Remaining => SortKey::Num(roll.get(i).map_or(0.0, |r| r.1 * (100.0 - t.percent as f64) / 100.0)),
        GCol::Start => SortKey::Date(t.start), GCol::Finish => SortKey::Date(t.finish),
        GCol::Custom(k) => {
            let v = p.custom_value(i, k as usize).trim();
            if v.is_empty() { SortKey::Missing }
            else if p.custom_fields.get(k as usize).is_some_and(|f| f.numeric) { v.replace(',', "").parse::<f64>().map(SortKey::Num).unwrap_or_else(|_| SortKey::Text(v.to_lowercase())) }
            else { SortKey::Text(v.to_lowercase()) }
        }
        GCol::Num | GCol::Check => SortKey::Missing,
    }
}

/// Sort task rows by the saved sort keys; ties keep their outline order.
pub fn sort_task_rows(p: &Project, sorts: &[GridSort], tasks: &mut [usize]) {
    let specs: Vec<(GCol, bool)> = sorts.iter().filter_map(|s| grid_col_from_key(p, &s.col).map(|c| (c, s.desc))).collect();
    if specs.is_empty() { return; }
    let roll = p.rollup_cost_work();
    let rows: HashMap<u32, usize> = if specs.iter().any(|(c, _)| *c == GCol::Depends) { p.tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect() } else { HashMap::new() };
    let mut keyed: Vec<(usize, Vec<SortKey>)> = tasks.iter().map(|&i| (i, specs.iter().map(|(c, _)| sort_key(p, i, *c, &roll, &rows)).collect())).collect();
    keyed.sort_by(|(a, ka), (b, kb)| {
        ka.iter().zip(kb).zip(&specs).map(|((x, y), (_, desc))| if *desc { x.order(y).reverse() } else { x.order(y) })
            .find(|o| *o != std::cmp::Ordering::Equal).unwrap_or_else(|| a.cmp(b))
    });
    for (slot, (i, _)) in tasks.iter_mut().zip(keyed) { *slot = i; }
}

fn has_phases(p: &Project) -> bool { let top = p.tasks.iter().map(|t| t.level).min().unwrap_or(1); p.tasks.iter().any(|t| t.level == top && t.summary) }

fn group_spec(p: &Project, i: usize, group: GridGroup, parents: &[Option<usize>], phases: &[Color32], phased: bool) -> Option<(String, String, Color32, (u8, String, i32))> {
    let t = p.tasks.get(i)?;
    Some(match group {
        GridGroup::None => return None,
        GridGroup::Phase if !phased => ("phase:all".into(), "All tasks".into(), th().accent, (0, String::new(), 0)),
        GridGroup::Phase => {
            let mut top = i;
            while let Some(k) = parents[top] { top = k; }
            (format!("phase:{}", p.tasks[top].uid), p.tasks[top].name.clone(), phases.get(top).copied().unwrap_or_else(|| th().accent), (0, String::new(), top as i32))
        }
        GridGroup::Person => match t.resource_uids().next().and_then(|u| p.res_by_uid(u)) {
            Some(r) => (format!("person:{}", r.uid), r.name.clone(), avatar_color(&r.name), (0, r.name.to_lowercase(), r.uid as i32)),
            None => ("person:none".into(), "No one assigned".into(), th().ink3, (1, String::new(), 0)),
        },
        GridGroup::Status => {
            let (n, label, col) = if t.percent >= 100 { (2, "Completed", th().success) } else if t.percent > 0 { (1, "In progress", th().accent) } else { (0, "Not started", th().ink3) };
            (format!("status:{n}"), label.into(), col, (0, String::new(), n))
        }
    })
}

/// Build the Grid's rows: filtered tasks, sorted, and optionally grouped.
#[allow(clippy::too_many_arguments)]
pub fn build_grid_rows(p: &Project, filter: &str, f: &GridFilter, hide_done: bool, today: NaiveDate, group: GridGroup, sorts: &[GridSort], closed: &HashSet<String>) -> Vec<GridRow> {
    if group == GridGroup::None {
        let mut tasks = visible_task_rows(p, filter, f, hide_done, today);
        sort_task_rows(p, sorts, &mut tasks);
        return tasks.into_iter().map(GridRow::Task).collect();
    }
    let hide_done = hide_done && f.status != Some(TaskProgress::Done);
    let mut tasks: Vec<usize> = (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary && task_matches_text(p, i, filter) && filter_matches(p, f, i, today) && !(hide_done && p.tasks[i].percent >= 100)).collect();
    sort_task_rows(p, sorts, &mut tasks);
    let (parents, phases, phased) = (p.parents(), phase_colors_for(p), has_phases(p));
    let mut buckets: Vec<(String, String, Color32, (u8, String, i32), Vec<usize>)> = vec![];
    for i in tasks {
        let Some((key, title, color, order)) = group_spec(p, i, group, &parents, &phases, phased) else { continue };
        match buckets.iter_mut().find(|b| b.0 == key) { Some(b) => b.4.push(i), None => buckets.push((key, title, color, order, vec![i])) }
    }
    buckets.sort_by(|a, b| a.3.cmp(&b.3));
    let mut rows = vec![];
    for (key, title, color, _, items) in buckets {
        let (count, done, shut) = (items.len(), items.iter().filter(|&&i| p.tasks[i].percent >= 100).count(), closed.contains(&key));
        rows.push(GridRow::Group { key, title, color, count, done });
        if !shut { rows.extend(items.into_iter().map(GridRow::Task)); }
    }
    rows
}

fn draw_chevron(p: &Painter, c: Pos2, closed: bool, col: Color32) { if closed { chevron_right(p, c, 5.0, col); } else { chevron_down(p, c, 5.5, col); } }
fn check_circle(p: &Painter, cc: Pos2, r: f32, done: bool, fill: Color32, ring: Stroke, hover_tick: bool) {
    if done { p.circle_filled(cc, r, fill); check_mark(p, cc, r * 0.47, Stroke::new(if r > 9.2 { 1.8 } else { 1.7 }, th().on_accent)); }
    else { p.circle_stroke(cc, r - 0.5, ring); if hover_tick { check_mark(p, cc, 4.0, Stroke::new(1.3, th().ink2)); } }
}
fn avatar_stack(p: &Painter, names: &[String], origin: Pos2, r: f32, step: f32, max_slots: usize) {
    let shown = if names.len() > max_slots { max_slots.saturating_sub(1) } else { names.len() };
    for (k, nm) in names.iter().take(shown).enumerate() { avatar(p, pos2(origin.x + k as f32 * step, origin.y), r, nm); }
    if names.len() > shown && max_slots > 0 {
        let c = pos2(origin.x + shown as f32 * step, origin.y);
        p.circle_filled(c, r, th().chip); p.text(c, Align2::CENTER_CENTER, format!("+{}", names.len() - shown), sb(11.0), th().ink);
    }
}
#[allow(clippy::too_many_arguments)]
fn due_pill(p: &Painter, x: f32, cy: f32, label: String, finish: NaiveDateTime, pct: u8, today: NaiveDate, pill_font: FontId, plain_font: FontId, h: f32, clock: bool) {
    match due_state(finish, pct, today) {
        Some((fill, is_today)) => {
            let (g, pad_l) = (p.layout_no_wrap(if is_today { "Today".into() } else { label }, pill_font, th().ink), if clock { 22.0 } else { 10.0 });
            let pr = Rect::from_min_size(pos2(x, cy - h / 2.0), vec2(g.size().x + pad_l + if clock { 8.0 } else { 10.0 }, h));
            p.rect_filled(pr, h / 2.0, fill);
            if clock { crate::icons::draw(p, Icon::Clock, pos2(pr.left() + 13.0, cy), 11.0, th().ink2); }
            put(p, pos2(pr.left() + pad_l, cy), g, th().ink);
        }
        None => {
            if clock { crate::icons::draw(p, Icon::Clock, pos2(x + 12.0, cy), 11.0, th().ink3); }
            p.text(pos2(x + if clock { 22.0 } else { 6.0 }, cy), Align2::LEFT_CENTER, label, plain_font, if clock { th().ink2 } else { th().ink });
        }
    }
}
fn progress_bar(p: &Painter, r: Rect, pct: u8, fill: Color32) {
    let rad = r.height() / 2.0;
    p.rect_filled(r, rad, th().chip);
    if pct > 0 { p.rect_filled(Rect::from_min_size(r.min, vec2((r.width() * pct as f32 / 100.0).max(r.height()), r.height())), rad, fill); }
}
fn paint_ghost(lp: &Painter, ghost: Rect, text: &str, pad: f32, max_w: f32) {
    lp.rect_filled(ghost, 6.0, th().raised); lp.rect_stroke(ghost, 4.0, Stroke::new(1.5, th().accent), StrokeKind::Inside);
    put(lp, pos2(ghost.left() + pad, ghost.center().y), trunc(lp, text, rg(14.0), th().ink, max_w), th().ink);
}

impl PlanApp {
    /// All movable columns (everything after the name) in the user's order, hidden ones included.
    pub fn grid_movable_order(&self) -> Vec<GCol> {
        let mut defaults: Vec<GCol> = GCOL_SPEC.iter().map(|s| s.0).filter(|c| c.movable()).collect();
        defaults.extend((0..self.proj.custom_fields.len().min(255)).map(|k| GCol::Custom(k as u8)));
        let mut out = vec![];
        for key in &self.proj.grid_order {
            if let Some(c) = grid_col_from_key(&self.proj, key) { if defaults.contains(&c) && !out.contains(&c) { out.push(c); } }
        }
        for c in defaults { if !out.contains(&c) { out.push(c); } }
        out
    }

    pub fn grid_col_hidden(&self, c: GCol) -> bool { let key = self.col_key(c); self.proj.grid_hidden.iter().any(|k| *k == key || GCol::from_key(k) == Some(c)) }
    pub fn col_key(&self, c: GCol) -> String { match c { GCol::Custom(k) => self.proj.custom_fields.get(k as usize).map_or_else(|| c.key(), |f| format!("custom:{}", f.name)), _ => c.key() } }
    pub fn gcol_project_name(&self, c: GCol) -> &'static str { c.spec().map_or("", |s| s.6) }
    pub fn gcol_title(&self, c: GCol) -> String { match c { GCol::Custom(k) => self.col_title(Col::Custom(k)), _ => c.spec().map_or("", |s| if self.simple() { s.5 } else { s.4 }).into() } }
    pub fn grid_col_width(&self, c: GCol) -> f32 { self.grid_col_width_override(c).unwrap_or_else(|| c.width()) }
    pub fn grid_col_width_override(&self, c: GCol) -> Option<f32> { self.prefs.grid_widths.get(&self.col_key(c)).copied() }
    pub fn set_grid_col_width(&mut self, c: GCol, w: f32) { self.prefs.grid_widths.insert(self.col_key(c), w.clamp(44.0, 900.0)); }
    fn remember_columns(&mut self) { (self.prefs.grid_order, self.prefs.grid_hidden, self.prefs.table_order) = (self.proj.grid_order.clone(), self.proj.grid_hidden.clone(), self.table_order.clone()); self.save_prefs(); }
    pub fn grid_columns(&self) -> Vec<GCol> {
        let (mut v, simple) = (vec![GCol::Num, GCol::Check, GCol::Name], self.simple());
        v.extend(self.grid_movable_order().into_iter().filter(|c| !self.grid_col_hidden(*c) && !(simple && matches!(c, GCol::Effort | GCol::Remaining))));
        v
    }
    pub fn move_grid_column(&mut self, c: GCol, to: usize) {
        let order = self.grid_movable_order();
        let (mut visible, hidden): (Vec<GCol>, Vec<GCol>) = order.iter().copied().filter(|x| *x != c).partition(|x| !self.grid_col_hidden(*x));
        let old = order.iter().copied().filter(|x| !self.grid_col_hidden(*x)).position(|x| x == c);
        visible.insert(to.min(visible.len()), c); visible.extend(hidden);
        self.proj.grid_order = visible.iter().map(|x| self.col_key(*x)).collect();
        self.remember_columns();
        if old != Some(to) { self.status = format!("Moved the \"{}\" column.", self.gcol_title(c)); }
    }
    pub fn show_grid_column(&mut self, c: GCol, show: bool) {
        let key = self.col_key(c);
        self.proj.grid_hidden.retain(|k| *k != key && GCol::from_key(k) != Some(c));
        if !show { self.proj.grid_hidden.push(key); self.status = format!("Hid the \"{}\" column. Show it again with the Columns button at the top-left of the grid.", self.gcol_title(c)); }
        self.remember_columns();
    }

    fn text_width(ctx: &Context, text: &str, font: FontId) -> f32 { if text.is_empty() { 0.0 } else { ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::BLACK).size().x) } }
    fn task_people(&self, i: usize) -> Vec<String> { self.proj.tasks[i].resource_uids().filter_map(|u| self.proj.res_by_uid(u)).map(|r| r.name.clone()).collect() }
    fn dep_labels(&self, i: usize) -> Vec<String> {
        let ids: Vec<usize> = self.proj.tasks[i].preds.iter().filter_map(|l| self.proj.index_of_uid(l.pred)).map(|r| r + 1).collect();
        ids.iter().map(|&id| if self.simple() && ids.len() == 1 { crate::easy::short_name(&self.proj.tasks[id - 1].name) } else { id.to_string() }).collect()
    }
    fn grid_cell_text(&self, i: usize, c: GCol, roll: &[(f64, f64)]) -> String {
        let t = &self.proj.tasks[i];
        match c {
            GCol::Duration => self.proj.fmt_dur(t.duration),
            GCol::Effort => hours(roll.get(i).map_or(0.0, |r| r.1)),
            GCol::Remaining => hours(roll.get(i).map_or(0.0, |r| r.1 * (100.0 - t.percent as f64) / 100.0)),
            GCol::Start => if self.simple() { crate::easy::friendly_date(t.start.date(), self.today) } else { us_date(t.start) },
            GCol::Finish => if self.simple() { crate::easy::friendly_date(t.finish.date(), self.today) } else { us_date(t.finish) },
            GCol::Pct => format!("{}%", t.percent), GCol::Custom(k) => self.proj.custom_value(i, k as usize).to_string(), _ => String::new(),
        }
    }
    fn grid_auto_width(&self, c: GCol, ctx: &Context) -> f32 {
        let m = |text: &str, font: FontId| Self::text_width(ctx, text, font);
        let mut w = m(&self.gcol_title(c), rg(14.0)) + if c == GCol::Name { 60.0 } else { 44.0 };
        let roll = if matches!(c, GCol::Effort | GCol::Remaining) { self.proj.rollup_cost_work() } else { vec![] };
        for i in self.grid_task_rows() {
            let (t, font) = (&self.proj.tasks[i], if self.proj.tasks[i].summary { sb(15.0) } else { rg(15.0) });
            let need = match c {
                GCol::Num | GCol::Check => 34.0,
                GCol::Name => 30.0 + (t.level as f32 - 1.0) * 22.0 + m(&t.name, font) + 36.0,
                GCol::Assigned => { let ns = self.task_people(i); match ns.len() { 0 => 0.0, 1 => 42.0 + m(&ns[0], font) + 10.0, n => 32.0 * n as f32 + 18.0 } }
                GCol::Depends => { let ls = self.dep_labels(i); if ls.is_empty() { 0.0 } else { 14.0 + ls.iter().map(|s| (m(s, rg(14.0)) + 16.0).max(28.0) + 6.0).sum::<f32>() } }
                GCol::Duration | GCol::Start => m(&self.grid_cell_text(i, c, &roll), font) + 24.0,
                _ => m(&self.grid_cell_text(i, c, &roll), font) + 32.0,
            };
            w = w.max(need);
        }
        w.clamp(if c == GCol::Name { 140.0 } else { 60.0 }, 900.0)
    }
    pub fn auto_fit_grid_column(&mut self, c: GCol, ctx: &Context) { let w = self.grid_auto_width(c, ctx); self.set_grid_col_width(c, w); self.save_prefs(); self.status = format!("Auto-fit the \"{}\" column.", self.gcol_title(c)); }
    pub fn auto_fit_grid_columns(&mut self, ctx: &Context) {
        let widths: Vec<(GCol, f32)> = self.grid_columns().into_iter().filter(|c| *c == GCol::Name || c.movable()).map(|c| (c, self.grid_auto_width(c, ctx))).collect();
        for (c, w) in widths { self.set_grid_col_width(c, w); }
        self.save_prefs(); self.status = "Auto-fit all columns.".into();
    }

    pub fn grid_rows(&self) -> Vec<GridRow> { build_grid_rows(&self.proj, &self.filter, &self.grid_filter, self.prefs.hide_done, self.today, self.prefs.grid_group, &self.prefs.grid_sort, &self.grid_groups_closed) }
    pub fn grid_task_rows(&self) -> Vec<usize> { self.grid_rows().into_iter().filter_map(|r| match r { GridRow::Task(i) => Some(i), _ => None }).collect() }
    pub fn grid_filter_active(&self) -> bool { !self.grid_filter.is_empty() }
    pub fn grid_sort_specs(&self) -> Vec<(GCol, bool)> { self.prefs.grid_sort.iter().filter_map(|s| grid_col_from_key(&self.proj, &s.col).map(|c| (c, s.desc))).collect() }
    pub fn grid_sort_pos(&self, c: GCol) -> Option<(usize, bool)> { let key = self.col_key(c); self.prefs.grid_sort.iter().position(|s| s.col == key).map(|k| (k, self.prefs.grid_sort[k].desc)) }
    pub fn grid_group_summary(&self) -> Option<String> { (self.prefs.grid_group != GridGroup::None).then(|| self.prefs.grid_group.label().to_string()) }
    pub fn grid_view_active(&self) -> bool { self.grid_filter_active() || !self.grid_sort_specs().is_empty() || self.prefs.grid_group != GridGroup::None }
    pub fn clear_grid_filters(&mut self) { self.filter.clear(); self.grid_filter = GridFilter::default(); self.grid_scroll_y = 0.0; self.status = "Filters cleared".into(); }
    pub fn clear_grid_sort(&mut self) { if !self.prefs.grid_sort.is_empty() { self.prefs.grid_sort.clear(); self.finish_sort_change("Back to outline order"); } }
    fn finish_sort_change(&mut self, msg: impl Into<String>) { self.grid_scroll_y = 0.0; self.save_prefs(); self.status = msg.into(); }
    pub fn grid_filter_summary(&self) -> String {
        let f = &self.grid_filter;
        let mut parts: Vec<String> = [f.status.map(|s| s.label().into()), f.due.map(|d| d.label().into()), f.person.as_ref().map(|p| p.label())].into_iter().flatten().collect();
        for (on, s) in [(f.critical, "Critical path"), (f.milestone, "Milestones"), (f.notes, "With notes")] { if on { parts.push(s.into()); } }
        parts.join(" · ")
    }
    pub fn grid_sort_summary(&self) -> Option<String> {
        let specs = self.grid_sort_specs();
        if specs.is_empty() { return None; }
        let mut names: Vec<String> = specs.iter().take(2).map(|(c, desc)| format!("{} {}", self.gcol_title(*c), if *desc { "↓" } else { "↑" })).collect();
        if specs.len() > 2 { names.push(format!("+{}", specs.len() - 2)); }
        Some(names.join(", "))
    }
    pub fn grid_group_key(&self, i: usize) -> Option<String> {
        let parents = if self.prefs.grid_group == GridGroup::Phase { self.proj.parents() } else { vec![] };
        group_spec(&self.proj, i, self.prefs.grid_group, &parents, &[], has_phases(&self.proj)).map(|s| s.0)
    }
    pub fn reset_grid_view(&mut self) {
        self.filter.clear(); self.grid_filter = GridFilter::default(); self.prefs.grid_sort.clear(); self.prefs.grid_group = GridGroup::None;
        self.grid_groups_closed.clear(); (self.grid_scroll_y, self.grid_scroll_x) = (0.0, 0.0);
        self.save_prefs(); self.status = "Filters, sort and grouping cleared".into();
    }
    pub fn save_grid_view(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() { return; }
        let view = SavedView { name: name.into(), filter: self.filter.clone(), grid_filter: self.grid_filter.clone(), sort: self.prefs.grid_sort.clone(), group: self.prefs.grid_group };
        if let Some(old) = self.prefs.saved_views.iter_mut().find(|v| v.name.eq_ignore_ascii_case(name)) { *old = view; } else { self.prefs.saved_views.push(view); }
        self.save_prefs(); self.status = format!("Saved the view \"{name}\"");
    }
    pub fn apply_saved_view(&mut self, k: usize) {
        let Some(v) = self.prefs.saved_views.get(k).cloned() else { return };
        (self.filter, self.grid_filter, self.prefs.grid_sort, self.prefs.grid_group) = (v.filter, v.grid_filter, v.sort, v.group);
        self.grid_groups_closed.clear(); (self.grid_scroll_y, self.grid_scroll_x) = (0.0, 0.0); self.sel.clear(); self.edit = None; self.view = View::Grid;
        self.save_prefs(); self.status = format!("View: {}", v.name);
    }
    pub fn delete_saved_view(&mut self, k: usize) { if k < self.prefs.saved_views.len() { let name = self.prefs.saved_views.remove(k).name; self.save_prefs(); self.status = format!("Deleted the view \"{name}\""); } }
    pub fn sort_grid_column(&mut self, c: GCol, desc: bool, add: bool) {
        let key = self.col_key(c);
        if add {
            if let Some(s) = self.prefs.grid_sort.iter_mut().find(|s| s.col == key) { s.desc = desc; } else { self.prefs.grid_sort.push(GridSort { col: key, desc }); }
        } else { self.prefs.grid_sort = vec![GridSort { col: key, desc }]; }
        let msg = format!("Sorted by {}{}. The sort is in the Sort menu.", self.gcol_title(c), if desc { " (reverse)" } else { "" });
        self.finish_sort_change(msg);
    }
    pub fn remove_grid_sort(&mut self, c: GCol) { let key = self.col_key(c); self.prefs.grid_sort.retain(|s| s.col != key); let msg = format!("No longer sorted by {}", self.gcol_title(c)); self.finish_sort_change(msg); }
    pub fn reverse_grid_sort(&mut self, c: GCol) {
        let key = self.col_key(c);
        if let Some(s) = self.prefs.grid_sort.iter_mut().find(|s| s.col == key) { s.desc = !s.desc; let msg = format!("Sorted by {} the other way", self.gcol_title(c)); self.finish_sort_change(msg); }
    }
    fn scroll_input(&self, ctx: &Context, full: Rect) -> Option<(Vec2, bool)> {
        (ctx.pointer_hover_pos().is_some_and(|hp| full.contains(hp)) && self.dialog.is_none() && self.menu.is_none() && self.palette.is_none())
            .then(|| ctx.input(|i| (i.smooth_scroll_delta, i.modifiers.shift)))
    }

    pub fn grid_view(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let (sb_w, bar_h) = (10.0, if self.grid_view_active() { 38.0 } else { 0.0 });
        let area = Rect::from_min_max(pos2(full.left() + 14.0, full.top() + bar_h), pos2(full.right() - sb_w - 2.0, full.bottom() - sb_w));
        let (cols, rows, n) = (self.grid_columns(), self.grid_rows(), self.proj.tasks.len());
        let frozen_fixed = self.grid_col_width(GCol::Num) + self.grid_col_width(GCol::Check);
        let rest: f32 = cols.iter().filter(|c| c.movable()).map(|c| self.grid_col_width(*c)).sum();
        let min_name = if self.compact { (area.width() - frozen_fixed - 110.0).clamp(130.0, 300.0) } else { 300.0 };
        let name_w = self.grid_col_width_override(GCol::Name).map_or_else(|| (area.width() - frozen_fixed - rest).clamp(min_name, 460.0), |w| w.clamp(140.0, (area.width() - frozen_fixed - 100.0).max(140.0)));
        let (frozen_right, body, content_h) = (area.left() + frozen_fixed + name_w, Rect::from_min_max(pos2(area.left(), area.top() + G_HEAD_H), area.max), (rows.len() as f32 + 2.0) * G_ROW_H);
        let (scroll_view, task_pos) = ((area.right() - frozen_right).max(50.0), |i: usize| rows.iter().position(|r| matches!(r, GridRow::Task(x) if *x == i)));
        let (max_sx, row_task, ctx) = ((rest - scroll_view).max(0.0), |k: usize| rows.get(k).and_then(|r| match r { GridRow::Task(i) => Some(*i), _ => None }), ui.ctx().clone());
        if let Some((d, shift)) = self.scroll_input(&ctx, full) {
            if shift { self.grid_scroll_x -= d.y + d.x; } else { self.grid_scroll_y -= d.y; self.grid_scroll_x -= d.x; }
        }
        if let Some(k) = self.pending_scroll_to.take().and_then(task_pos) {
            let y = k as f32 * G_ROW_H;
            if y < self.grid_scroll_y { self.grid_scroll_y = y; } else if y + G_ROW_H > self.grid_scroll_y + body.height() { self.grid_scroll_y = y + G_ROW_H - body.height(); }
        }
        self.grid_scroll_y = self.grid_scroll_y.clamp(0.0, (content_h - body.height()).max(0.0));
        self.grid_scroll_x = self.grid_scroll_x.clamp(0.0, max_sx);

        let (mut col_x, mut x, mut sx) = (Vec::with_capacity(cols.len()), area.left(), frozen_right - self.grid_scroll_x);
        for &c in &cols {
            let w = if c == GCol::Name { name_w } else { self.grid_col_width(c) };
            let cx = if c.movable() { let p = sx; sx += w; p } else { let p = x; x += w; p };
            col_x.push((c, cx, w));
        }
        let (frozen_clip, scroll_clip) = (Rect::from_min_max(pos2(area.left(), full.top()), pos2(frozen_right, area.bottom())), Rect::from_min_max(pos2(frozen_right, full.top()), pos2(area.right(), area.bottom())));
        let (clip_for, painter) = (|c: GCol| if c.movable() { scroll_clip } else { frozen_clip }, ui.painter_at(full));
        painter.rect_filled(full, 0.0, th().surface);

        // ---- active filter, sort and group chips ----
        if bar_h > 0.0 {
            let chips = [self.grid_filter_active().then(|| (format!("Filter · {}", self.grid_filter_summary()), Menu::Filter)),
                self.grid_sort_summary().map(|s| (format!("Sort · {s}"), Menu::Sort)), self.grid_group_summary().map(|g| (format!("Group · {g}"), Menu::Group))];
            let (mut cx, limit, mut right) = (full.left() + 14.0, full.right() - 182.0, full.right() - 12.0);
            for (label, menu) in chips.into_iter().flatten() {
                if limit - cx < 90.0 { continue; }
                let g = trunc(&painter, &label, md(12.5), th().accent_ink, (limit - cx - 28.0).clamp(60.0, 320.0));
                let r = Rect::from_min_size(pos2(cx, full.top() + 5.0), vec2(g.size().x + 28.0, 28.0));
                let resp = ui.interact(r, Id::new(("grid_chip", label.as_str())), Sense::click()).on_hover_text("Click to change this");
                painter.rect_filled(r, 8.0, if resp.hovered() { mix(th().accent_soft, th().accent, 0.12) } else { th().accent_soft });
                put(&painter, pos2(r.left() + 14.0, r.center().y), g, th().accent_ink);
                if resp.clicked() { self.toggle_menu(menu, pos2(r.left(), r.bottom() + 4.0)); }
                cx += r.width() + 8.0;
            }
            for (label, id, act) in [("Reset view", "grid_clear_view", Action::ResetGridView), ("Save view", "grid_save_view", Action::SaveGridView)] {
                let g = painter.layout_no_wrap(label.into(), md(12.5), th().ink2);
                let r = Rect::from_min_size(pos2(right - g.size().x - 20.0, full.top() + 5.0), vec2(g.size().x + 20.0, 28.0));
                let resp = ui.interact(r, Id::new(id), Sense::click());
                if resp.hovered() { painter.rect_filled(r, 8.0, th().hover); }
                put(&painter, pos2(r.left() + 10.0, r.center().y), g, th().ink2);
                if resp.clicked() { self.actions.push(act); }
                right -= r.width() + 4.0;
            }
            painter.line_segment([pos2(full.left(), full.top() + bar_h), pos2(full.right(), full.top() + bar_h)], Stroke::new(1.0, th().line));
        }
        painter.line_segment([pos2(area.left(), body.top()), pos2(area.right(), body.top())], Stroke::new(1.0, th().line));

        // ---- column headers (move, menu, columns picker, labels, resize, drag) ----
        let head_top = area.top();
        for &(c, cx, cw) in &col_x {
            if !c.movable() { continue; }
            let hr = Rect::from_min_max(pos2(cx + 4.0, head_top), pos2(cx + cw - 5.0, head_top + G_HEAD_H)).intersect(scroll_clip);
            if hr.width() < 4.0 { continue; }
            let (mut r, pn) = (ui.interact(hr, Id::new(("grid_head", c.key())), Sense::click_and_drag()), self.gcol_project_name(c));
            if self.simple() && !pn.is_empty() && pn != self.gcol_title(c) && self.col_drag.is_none() { r = r.on_hover_text(format!("Called \"{pn}\" in Microsoft Project. Drag to move, click for options.")); }
            if r.hovered() && self.col_drag.is_none() { painter.with_clip_rect(hr).rect_filled(hr.shrink2(vec2(2.0, 6.0)), 3.0, th().hover); ctx.set_cursor_icon(CursorIcon::Grab); }
            if r.drag_started() { self.col_drag = Some(c); self.menu = None; }
            if r.clicked() { self.toggle_menu(Menu::Column(c), pos2(cx, head_top + G_HEAD_H)); }
        }
        {
            let (corner, open) = (Rect::from_min_size(pos2(area.left(), head_top), vec2(frozen_fixed, G_HEAD_H)), matches!(self.menu, Some((Menu::Columns, _))));
            let (r, btn, col) = (ui.interact(corner, Id::new("grid_columns_btn"), Sense::click()).on_hover_text("Show or hide columns"), Rect::from_center_size(corner.center(), vec2(48.0, 30.0)), if open { th().accent } else { th().ink2 });
            if r.hovered() || open { painter.rect_filled(btn, 6.0, th().hover); ctx.set_cursor_icon(CursorIcon::PointingHand); }
            crate::icons::draw(&painter, Icon::Sheet, pos2(btn.center().x - 6.0, btn.center().y), 15.0, col);
            chevron_down(&painter, pos2(btn.center().x + 12.0, btn.center().y + 1.0), 4.0, col);
            let mut clicked = r.clicked();
            if let Some(&(_, cx, cw)) = col_x.iter().find(|x| x.0 == GCol::Name) {
                let nr = Rect::from_min_size(pos2(cx, head_top), vec2((cw - 5.0).max(1.0), G_HEAD_H)).intersect(frozen_clip);
                let nresp = ui.interact(nr, Id::new("grid_head_name"), Sense::click()).on_hover_text("Show or hide columns");
                if nresp.hovered() && self.col_drag.is_none() { painter.with_clip_rect(nr).rect_filled(nr.shrink2(vec2(2.0, 6.0)), 3.0, th().hover); ctx.set_cursor_icon(CursorIcon::PointingHand); }
                clicked |= nresp.clicked();
            }
            if clicked { self.toggle_menu(Menu::Columns, pos2(area.left(), head_top + G_HEAD_H)); }
        }
        for &(c, cx, cw) in &col_x {
            let title = self.gcol_title(c);
            if !title.is_empty() {
                let (hp, cy) = (painter.with_clip_rect(Rect::from_min_max(pos2(cx, head_top), pos2(cx + cw, head_top + G_HEAD_H)).intersect(clip_for(c))), head_top + G_HEAD_H / 2.0);
                let g = trunc(&hp, &title, rg(14.0), th().ink2, cw - 34.0);
                let tx = if c.right() { cx + cw - 30.0 - g.size().x } else if c == GCol::Name { cx + 30.0 } else { cx + 8.0 };
                let gw = put(&hp, pos2(tx, cy), g, th().ink2);
                if let Some((k, desc)) = self.grid_sort_pos(c) {
                    let arrow = if desc { "▼" } else { "▲" };
                    let sg = hp.layout_no_wrap(if self.prefs.grid_sort.len() > 1 { format!("{arrow}{}", k + 1) } else { arrow.into() }, sb(10.0), th().accent);
                    put(&hp, pos2((tx + gw + 8.0).min(cx + cw - sg.size().x - 6.0), cy), sg, th().accent);
                } else { chevron_down(&hp, pos2(tx + gw + 10.0, cy + 1.0), 4.0, th().ink2); }
            }
            if c == GCol::Name || c.movable() {
                let edge = cx + cw;
                let hr = Rect::from_min_max(pos2(edge - 5.0, head_top), pos2(edge + 5.0, head_top + G_HEAD_H)).intersect(clip_for(c));
                if hr.width() >= 2.0 {
                    let r = ui.interact(hr, Id::new(("grid_resize", c.key())), Sense::click_and_drag()).on_hover_text("Drag to resize · double-click to auto-fit");
                    if r.hovered() || r.dragged() { ctx.set_cursor_icon(CursorIcon::ResizeHorizontal); painter.line_segment([pos2(edge, head_top + 8.0), pos2(edge, head_top + G_HEAD_H - 8.0)], Stroke::new(1.5, th().accent)); }
                    if r.double_clicked() { self.auto_fit_grid_column(c, &ctx); } else if r.dragged() { self.set_grid_col_width(c, cw + r.drag_delta().x); }
                    if r.drag_stopped() { self.save_prefs(); }
                }
            }
        }
        if let Some(dc) = self.col_drag {
            let (ptr, released, down) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.any_released(), i.pointer.primary_down()));
            if let Some(pp) = ptr {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                let others: Vec<(GCol, f32, f32)> = col_x.iter().copied().filter(|x| x.0.movable() && x.0 != dc).collect();
                let target = others.iter().filter(|x| x.1 + x.2 / 2.0 < pp.x).count();
                let gap_x = (if target == 0 { others.first().map_or(frozen_right, |x| x.1) } else { others[target - 1].1 + others[target - 1].2 }).clamp(frozen_right, area.right());
                let (lp, title) = (ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("col_drag"))), self.gcol_title(dc));
                let gw = Self::text_width(&ctx, &title, rg(14.0));
                lp.line_segment([pos2(gap_x, head_top + 4.0), pos2(gap_x, area.bottom())], Stroke::new(2.0, th().accent));
                paint_ghost(&lp, Rect::from_min_size(pos2(pp.x - 20.0, head_top + 6.0), vec2(gw + 24.0, G_HEAD_H - 12.0)), &title, 12.0, gw + 4.0);
                if pp.x > area.right() - 40.0 { self.grid_scroll_x = (self.grid_scroll_x + 10.0).min(max_sx); } else if pp.x < frozen_right + 30.0 { self.grid_scroll_x = (self.grid_scroll_x - 10.0).max(0.0); }
                ctx.request_repaint();
                if released || !down { self.actions.push(Action::MoveColumn(dc, target)); self.col_drag = None; }
            } else if released || !down { self.col_drag = None; }
        }

        // ---- rows ----
        let (bp, hover) = (painter.with_clip_rect(body), ctx.pointer_hover_pos().filter(|p| body.contains(*p) && self.menu.is_none()));
        let (first, count) = ((self.grid_scroll_y / G_ROW_H).floor().max(0.0) as usize, (body.height() / G_ROW_H).ceil() as usize + 2);
        let (roll, today, editing_row) = (self.proj.rollup_cost_work(), self.today, self.edit.as_ref().filter(|e| !e.resource).map(|e| e.row));
        for k in first..(first + count).min(rows.len() + 1) {
            let y = body.top() + k as f32 * G_ROW_H - self.grid_scroll_y;
            let row = Rect::from_min_max(pos2(area.left(), y), pos2(area.right(), y + G_ROW_H));
            let hovered = hover.is_some_and(|p| row.contains(p));
            if k == rows.len() {
                if hovered { bp.rect_filled(row, 0.0, th().hover); }
                if editing_row != Some(n) {
                    let c = pos2(area.left() + frozen_fixed + 14.0, row.center().y);
                    bp.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], Stroke::new(1.4, th().accent));
                    bp.line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)], Stroke::new(1.4, th().accent));
                    bp.text(pos2(c.x + 16.0, c.y), Align2::LEFT_CENTER, "Add new task", rg(14.5), th().ink2);
                }
                continue;
            }
            let i = match &rows[k] {
                GridRow::Task(i) => *i,
                GridRow::Group { key, title, color, count, done } => {
                    bp.rect_filled(row, 0.0, if hovered { th().hover } else { th().sunken });
                    bp.line_segment([pos2(area.left(), row.top()), pos2(area.right(), row.top())], Stroke::new(1.0, th().line_strong));
                    bp.line_segment([pos2(area.left(), row.bottom()), pos2(area.right(), row.bottom())], Stroke::new(1.0, th().line));
                    draw_chevron(&bp, pos2(row.left() + 14.0, row.center().y), self.grid_groups_closed.contains(key), th().ink2);
                    bp.circle_filled(pos2(row.left() + 30.0, row.center().y), 4.0, *color);
                    put(&bp, pos2(row.left() + 42.0, row.center().y), trunc(&bp, title, sb(13.5), th().ink, (row.width() - 190.0).max(60.0)), th().ink);
                    let right = if *done > 0 { format!("{done} of {count} done") } else { format!("{count} task{}", if *count == 1 { "" } else { "s" }) };
                    bp.text(pos2(row.right() - 16.0, row.center().y), Align2::RIGHT_CENTER, right, md(12.0), th().ink2);
                    if hovered { ctx.set_cursor_icon(CursorIcon::PointingHand); }
                    continue;
                }
            };
            let t = &self.proj.tasks[i];
            let (selected, done, edit_here) = (self.sel.contains(&i), t.percent >= 100, editing_row == Some(i));
            if selected && self.sel.len() > 1 { bp.rect_filled(row, 0.0, th().accent_soft); } else if hovered || edit_here { bp.rect_filled(row, 0.0, th().hover); }
            bp.line_segment([pos2(area.left(), row.bottom()), pos2(area.right(), row.bottom())], Stroke::new(1.0, th().line));
            let (font, edit_col) = (if t.summary { sb(15.0) } else { rg(15.0) }, self.edit.as_ref().filter(|_| edit_here).map(|e| e.col));
            for &(c, cx, cw) in &col_x {
                if c != GCol::Name && edit_col.is_some() && c.edit_col() == edit_col { continue; }
                let cell = Rect::from_min_max(pos2(cx, y), pos2(cx + cw, y + G_ROW_H));
                let (p, cy) = (bp.with_clip_rect(cell.intersect(clip_for(c)).intersect(body)), cell.center().y);
                match c {
                    GCol::Num => { p.text(pos2(cell.center().x, cy), Align2::CENTER_CENTER, (i + 1).to_string(), rg(14.0), th().ink); }
                    GCol::Check => { let cc = pos2(cell.center().x, cy); check_circle(&p, cc, 9.5, done, th().accent, Stroke::new(1.2, th().ink), hover.is_some_and(|h| h.distance(cc) < 11.0)); }
                    GCol::Name => {
                        let x0 = cell.left() + 8.0 + (t.level as f32 - 1.0) * 22.0;
                        if i + 1 < n && self.proj.tasks[i + 1].level > t.level { draw_chevron(&p, pos2(x0 + 6.0, cy), t.collapsed, th().ink); }
                        let (tx, selected_one, col) = (x0 + 22.0, selected && self.sel.len() == 1 && !edit_here, if done && !t.summary { th().ink2 } else { th().ink });
                        if edit_col != Some(Col::Name) {
                            let gw = put(&p, pos2(tx, cy), trunc(&p, &t.name, font.clone(), col, cell.right() - tx - if selected_one { 64.0 } else { 12.0 }), col);
                            if done && !t.summary { p.line_segment([pos2(tx, cy + 1.0), pos2(tx + gw, cy + 1.0)], Stroke::new(1.0, th().ink2)); }
                            if t.is_milestone() { diamond(&p, pos2(tx + gw + 10.0, cy), 4.5, th().ink2); }
                        }
                        if selected_one {
                            p.rect_stroke(Rect::from_min_max(pos2(cell.left() + 2.0, y + 1.0), pos2(cell.right() - 2.0, y + G_ROW_H - 1.0)), 0.0, Stroke::new(1.5, th().accent), StrokeKind::Inside);
                            let ic = pos2(cell.right() - 46.0, cy);
                            p.circle_stroke(ic, 8.0, Stroke::new(1.2, th().accent)); p.text(ic + vec2(0.0, 0.5), Align2::CENTER_CENTER, "i", sb(11.0), th().accent);
                            for d in [-5.0, 0.0, 5.0] { p.circle_filled(pos2(cell.right() - 18.0, cy + d), 1.4, th().ink); }
                        } else if !t.notes.trim().is_empty() { crate::icons::draw(&p, Icon::Note, pos2(cell.right() - 14.0, cy), 13.0, th().ink3); }
                    }
                    GCol::Assigned => {
                        let (names, ax) = (self.task_people(i), cell.left() + 21.0);
                        if names.len() == 1 { avatar(&p, pos2(ax, cy), 13.0, &names[0]); put(&p, pos2(ax + 21.0, cy), trunc(&p, &names[0], rg(15.0), th().ink, cw - 52.0), th().ink); }
                        else if !names.is_empty() { avatar_stack(&p, &names, pos2(ax, cy), 13.0, 32.0, (((cw - 16.0) / 32.0).floor() as usize).max(1)); }
                    }
                    GCol::Depends => {
                        let (mut dx, labels) = (cell.left() + 8.0, self.dep_labels(i));
                        for (m, label) in labels.iter().enumerate() {
                            let g = p.layout_no_wrap(label.clone(), rg(14.0), th().ink);
                            let w = (g.size().x + 16.0).max(28.0);
                            if dx + w > cell.right() - 6.0 { p.text(pos2(dx + 2.0, cy), Align2::LEFT_CENTER, format!("+{}", labels.len() - m), rg(13.0), th().ink2); break; }
                            let chip = Rect::from_min_size(pos2(dx, cy - 14.0), vec2(w, 28.0));
                            p.rect_filled(chip, 2.0, th().chip); put(&p, pos2(chip.center().x - g.size().x / 2.0, cy), g, th().ink);
                            dx += w + 6.0;
                        }
                    }
                    GCol::Start => { p.text(pos2(cell.left() + 8.0, cy), Align2::LEFT_CENTER, self.grid_cell_text(i, c, &roll), font.clone(), th().ink); }
                    GCol::Finish => due_pill(&p, cell.left() + 2.0, cy, self.grid_cell_text(i, c, &roll), t.finish, t.percent, today, font.clone(), font.clone(), 28.0, false),
                    _ => {
                        let text = self.grid_cell_text(i, c, &roll);
                        if !text.is_empty() { let g = trunc(&p, &text, font.clone(), th().ink, cw - 20.0); put(&p, pos2(cell.right() - 16.0 - g.size().x, cy), g, th().ink); }
                    }
                }
            }
        }
        if rows.is_empty() {
            let (msg, hint) = if self.proj.tasks.is_empty() { ("No tasks yet.", "Click the row below to add the first one.") }
                else if self.grid_filter_active() || !self.filter.trim().is_empty() { ("No tasks match this view.", "Change or clear the filters to see the others.") }
                else { ("Nothing to show.", "Completed tasks are hidden.") };
            bp.text(pos2(body.center().x, body.center().y - 10.0), Align2::CENTER_CENTER, msg, rg(15.5), th().ink);
            bp.text(pos2(body.center().x, body.center().y + 12.0), Align2::CENTER_CENTER, hint, rg(12.5), th().ink2);
        }
        if max_sx > 0.0 && self.grid_scroll_x > 0.0 { painter.line_segment([pos2(frozen_right, area.top()), pos2(frozen_right, area.bottom())], Stroke::new(1.0, th().line)); }

        // ---- interaction ----
        let (resp, scroll_y, mods) = (ui.interact(body, ui.id().with("grid_body"), Sense::click_and_drag()), self.grid_scroll_y, ui.input(|i| i.modifiers));
        let locate = |pos: Pos2| -> (usize, Option<(GCol, f32, f32)>) {
            (((pos.y - body.top() + scroll_y) / G_ROW_H).floor().max(0.0) as usize, col_x.iter().copied().find(|(c, cx, cw)| pos.x >= *cx && pos.x < cx + cw && clip_for(*c).contains(pos)))
        };
        if self.edit.is_none() && self.col_drag.is_none() && self.board_drag.is_none() && self.menu.is_none() {
            if let Some((hp, (k, hit))) = resp.hover_pos().map(|hp| (hp, locate(hp))) {
                if let (Some(i), Some((c @ (GCol::Start | GCol::Finish), _, _))) = (row_task(k), hit) {
                    let d = if c == GCol::Start { self.proj.tasks[i].start.date() } else { self.proj.tasks[i].finish.date() };
                    let (head, why) = (format!("{} – {}", crate::easy::friendly_date(d, today), crate::easy::relative_days(d, today)), self.why_dates(i));
                    resp.clone().on_hover_ui(|ui| { ui.set_max_width(320.0); ui.label(RichText::new(head).strong()); for line in &why { ui.label(line); } });
                } else if let (Some(i), Some((GCol::Assigned, cx, cw))) = (row_task(k), hit) {
                    let names = self.task_people(i);
                    if names.len() > 1 {
                        let (cy, fit) = (body.top() + k as f32 * G_ROW_H - scroll_y + G_ROW_H / 2.0, (((cw - 16.0) / 32.0).floor() as usize).max(1));
                        let (shown, slot) = (if names.len() > fit { fit - 1 } else { names.len() }, ((hp.x - (cx + 8.0)) / 32.0).floor().max(0.0) as usize);
                        let centre = pos2(cx + 21.0 + slot as f32 * 32.0, cy);
                        if hp.distance(centre) <= 14.5 {
                            if slot < shown { people_tip(ui.ctx(), centre, 13.0, &names[slot..slot + 1]); }
                            else if slot == shown && names.len() > shown { people_tip(ui.ctx(), centre, 13.0, &names[shown..]); }
                        }
                    }
                }
            }
        }
        if let Some((pos, (k, hit))) = (resp.clicked() || resp.secondary_clicked()).then(|| resp.interact_pointer_pos()).flatten().map(|p| (p, locate(p))) {
            if let Some(GridRow::Group { key, .. }) = rows.get(k) {
                if resp.clicked() {
                    if !self.grid_groups_closed.remove(key) { self.grid_groups_closed.insert(key.clone()); }
                    let shown = self.grid_task_rows();
                    self.sel.retain(|i| shown.contains(i));
                    if self.anchor.is_some_and(|a| !self.sel.contains(&a)) { self.anchor = self.sel.first().copied(); }
                }
            } else if let Some(i) = row_task(k) {
                let (level, done) = (self.proj.tasks[i].level, self.proj.tasks[i].percent >= 100);
                let (is_parent, single_sel) = (i + 1 < n && self.proj.tasks[i + 1].level > level, self.sel.len() == 1 && self.sel[0] == i);
                match hit {
                    Some((GCol::Check, _, _)) if resp.clicked() => { (self.sel, self.anchor) = (vec![i], Some(i)); self.actions.push(Action::Percent(if done { 0 } else { 100 })); }
                    Some((GCol::Name, cx, _)) if resp.clicked() && is_parent && (cx + 4.0 + (level as f32 - 1.0) * 22.0..=cx + 26.0 + (level as f32 - 1.0) * 22.0).contains(&pos.x) => self.toggle_collapsed(i),
                    Some((GCol::Name, cx, cw)) if resp.clicked() && single_sel && pos.x >= cx + cw - 56.0 => {
                        if pos.x >= cx + cw - 30.0 { self.toggle_menu(Menu::Row(i), pos2(cx + cw - 30.0, body.top() + (k as f32 + 1.0) * G_ROW_H - scroll_y)); }
                        else { self.actions.push(Action::TaskInfo); }
                    }
                    _ if resp.secondary_clicked() => { if !self.sel.contains(&i) { (self.sel, self.anchor) = (vec![i], Some(i)); } self.menu = Some((Menu::Row(i), pos)); }
                    _ => if mods.shift {
                        let a = self.anchor.and_then(task_pos).unwrap_or(k);
                        self.sel = rows[a.min(k)..=a.max(k)].iter().filter_map(|r| match r { GridRow::Task(i) => Some(*i), _ => None }).collect();
                        self.anchor = Some(i);
                    } else if mods.command {
                        if let Some(p) = self.sel.iter().position(|&s| s == i) { self.sel.remove(p); } else { self.sel.push(i); }
                        self.anchor = Some(i);
                    } else {
                        (self.sel, self.anchor) = (vec![i], Some(i));
                        if single_sel { if let Some(col) = hit.and_then(|h| h.0.edit_col()) { self.start_edit(i, col); } }
                    },
                }
            } else if k == rows.len() && resp.clicked() { self.sel.clear(); self.start_edit(n, Col::Name); }
            else { self.sel.clear(); }
        }
        if let Some((k, hit)) = resp.double_clicked().then(|| resp.interact_pointer_pos()).flatten().map(locate) {
            if let Some(i) = row_task(k) { match hit.and_then(|h| h.0.edit_col()) { Some(c) => self.start_edit(i, c), None => { self.sel = vec![i]; self.actions.push(Action::TaskInfo); } } }
        }

        // ---- cell editor & scrollbars ----
        if let Some(e) = self.edit.clone().filter(|e| !e.resource) {
            let k = if e.row >= n { Some(rows.len()) } else { task_pos(e.row) };
            let gc = cols.iter().copied().find(|c| c.edit_col() == Some(e.col));
            match (k, gc.and_then(|g| col_x.iter().find(|c| c.0 == g).copied())) {
                (Some(k), Some((g, cx, cw))) => {
                    let y = body.top() + k as f32 * G_ROW_H - self.grid_scroll_y;
                    let text_x = if g == GCol::Name { cx + 30.0 + (if e.row < n { self.proj.tasks[e.row].level } else { 1 } as f32 - 1.0) * 22.0 } else { cx + 8.0 };
                    let (pad_left, left) = (5.0, if g.right() { cx + 2.0 } else { text_x - 6.5 });
                    let cell = Rect::from_min_max(pos2(left, y + 4.0), pos2(cx + cw - 2.5, y + G_ROW_H - 4.0)).intersect(clip_for(g));
                    let look = CellLook { font_size: 15.0, radius: 6.0, pad_left, pad_right: 12.0, right: g.right(), select_all: true };
                    if cell.width() > 20.0 { self.run_cell_editor(ui, cell, e, look); } else { self.edit = None; }
                }
                _ => self.edit = None,
            }
        }
        self.grid_scroll_y = scrollbar(ui, Rect::from_min_max(pos2(full.right() - sb_w, body.top()), pos2(full.right(), area.bottom())), true, self.grid_scroll_y, content_h, body.height(), "grid_v");
        if max_sx > 0.0 { self.grid_scroll_x = scrollbar(ui, Rect::from_min_max(pos2(frozen_right, area.bottom()), pos2(area.right(), full.bottom())), false, self.grid_scroll_x, rest, scroll_view, "grid_h"); }
    }

    // ---- Board ----

    pub fn board_view(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let p = ui.painter_at(full);
        p.rect_filled(full, 0.0, th().surface);
        let (n, filtering, phases) = (self.proj.tasks.len(), self.filtering(), self.phase_colors());
        let mut groups: [Vec<usize>; 3] = [vec![], vec![], vec![]];
        for (i, t) in self.proj.tasks.iter().enumerate() {
            if !t.summary && (!filtering || self.task_matches(i)) && self.board_person_matches(i) { groups[if t.percent >= 100 { 2 } else if t.percent > 0 { 1 } else { 0 }].push(i); }
        }
        let (titles, gap, card_h) = (["Not started", "In progress", "Completed"], 16.0, 112.0);
        let col_w = if self.compact { (full.width() - 56.0).clamp(220.0, 320.0) } else { ((full.width() - 32.0 - 2.0 * gap) / 3.0).clamp(250.0, 440.0) };
        let (content_w, left, top) = (32.0 + 3.0 * col_w + 2.0 * gap, full.left() + 16.0 - self.board_scroll_x, full.top() + 14.0);
        let (content_h, view_h, ctx) = (52.0 + groups.iter().map(|g| g.len()).max().unwrap_or(0) as f32 * (card_h + 10.0) + 20.0, full.height() - 8.0, ui.ctx().clone());
        if let Some((d, _)) = self.scroll_input(&ctx, full) { self.board_scroll -= d.y; self.board_scroll_x -= d.x; }
        self.board_scroll = self.board_scroll.clamp(0.0, (content_h - view_h).max(0.0));
        self.board_scroll_x = self.board_scroll_x.clamp(0.0, (content_w - full.width()).max(0.0));
        let (parents, pointer, released, mut drop_target) = (self.proj.parents(), ctx.pointer_interact_pos(), ctx.input(|i| i.pointer.any_released()), None);
        for (g, items) in groups.iter().enumerate() {
            let cx = left + g as f32 * (col_w + gap);
            let colr = Rect::from_min_max(pos2(cx, top), pos2(cx + col_w, full.bottom()));
            let hit_lane = self.board_drag.is_some() && pointer.is_some_and(|pp| colr.contains(pp));
            if hit_lane { drop_target = Some(g); }
            p.rect(Rect::from_min_max(colr.min, pos2(colr.right(), full.bottom() + 20.0)), 12.0, if hit_lane { th().accent_soft } else { th().sunken }, Stroke::new(1.0, if hit_lane { th().accent } else { th().line }), StrokeKind::Inside);
            p.circle_filled(pos2(cx + 20.0, top + 22.0), 4.5, [th().ink3, th().phases[4], th().success][g]);
            let tw = put(&p, pos2(cx + 32.0, top + 22.0), p.layout_no_wrap(titles[g].into(), sb(14.0), th().ink), th().ink);
            crate::modern::pill(&p, pos2(cx + 40.0 + tw, top + 22.0), &items.len().to_string(), md(11.5), th().chip, th().ink2);
            let cp = p.with_clip_rect(Rect::from_min_max(pos2(cx, top + 44.0), pos2(cx + col_w, full.bottom())));
            for (m, &i) in items.iter().enumerate() {
                let y = top + 50.0 + m as f32 * (card_h + 10.0) - self.board_scroll;
                if y > full.bottom() || y + card_h < top + 40.0 { continue; }
                let card = Rect::from_min_size(pos2(cx + 10.0, y), vec2(col_w - 20.0, card_h));
                let (selected, dragging, pc, pct, finish) = (self.sel.contains(&i), self.board_drag == Some(i), phases[i], self.proj.tasks[i].percent, self.proj.tasks[i].finish);
                let (done, cc, col) = (pct >= 100, pos2(card.left() + 22.0, card.top() + 24.0), if pct >= 100 { th().ink2 } else { th().ink });
                shadow(&cp, card, 10.0, if dragging { 18 } else { 6 }, if dragging { 6 } else { 1 });
                cp.rect_filled(card, 10.0, if dragging { th().raised } else { th().surface });
                cp.rect_stroke(card, 10.0, Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { th().accent } else { th().line }), StrokeKind::Inside);
                check_circle(&cp, cc, 9.0, done, th().success, Stroke::new(1.5, th().line_strong), false);
                let gw = put(&cp, pos2(card.left() + 40.0, cc.y), trunc(&cp, &self.proj.tasks[i].name, md(14.5), col, card.width() - 54.0), col);
                if done { cp.line_segment([pos2(card.left() + 40.0, cc.y + 1.0), pos2(card.left() + 40.0 + gw, cc.y + 1.0)], Stroke::new(1.0, th().ink2)); }
                if let Some(pi) = parents.get(i).copied().flatten() {
                    let g = cp.layout_no_wrap(self.proj.tasks[pi].name.clone(), md(11.5), deepen(pc));
                    let tr = Rect::from_min_size(pos2(card.left() + 40.0, card.top() + 37.0), vec2((g.size().x + 22.0).min(card.width() - 60.0), 20.0));
                    cp.rect_filled(tr, 6.0, mix(th().surface, pc, if th().dark { 0.22 } else { 0.12 })); cp.circle_filled(pos2(tr.left() + 9.0, tr.center().y), 3.0, pc);
                    put(&cp.with_clip_rect(tr.intersect(cp.clip_rect())), pos2(tr.left() + 16.0, tr.center().y), g, deepen(pc));
                }
                let (bar, by) = (Rect::from_min_size(pos2(card.left() + 40.0, card.top() + 66.0), vec2(card.width() - 92.0, 5.0)), card.bottom() - 22.0);
                progress_bar(&cp, bar, pct, if done { th().success } else { pc });
                cp.text(pos2(card.right() - 14.0, bar.center().y), Align2::RIGHT_CENTER, format!("{pct}%"), md(11.5), th().ink2);
                due_pill(&cp, card.left() + 34.0, by, us_date(finish), finish, pct, self.today, md(12.0), rg(12.5), 22.0, true);
                let rev: Vec<String> = self.task_people(i).into_iter().rev().take(4).collect();
                avatar_stack(&cp, &rev, pos2(card.right() - 22.0, by), 11.0, -18.0, 4);
                let resp = ui.interact(card.intersect(Rect::from_min_max(pos2(cx, top + 44.0), full.max)), Id::new(("card", i)), Sense::click_and_drag());
                if resp.clicked() { self.sel = vec![i]; if pointer.is_some_and(|pp| pp.distance(cc) < 12.0) { self.actions.push(Action::Percent(if done { 0 } else { 100 })); } else { self.anchor = Some(i); } }
                if resp.double_clicked() { self.sel = vec![i]; self.actions.push(Action::TaskInfo); }
                if resp.secondary_clicked() { self.sel = vec![i]; if let Some(pp) = pointer { self.menu = Some((Menu::Row(i), pp)); } }
                if resp.drag_started() { (self.board_drag, self.sel) = (Some(i), vec![i]); }
            }
        }
        if let Some(i) = self.board_drag {
            if let Some(pp) = pointer.filter(|_| i < n) {
                paint_ghost(&ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("card_ghost"))), Rect::from_min_size(pp - vec2(40.0, 20.0), vec2(240.0, 40.0)), &self.proj.tasks[i].name, 10.0, 220.0);
            }
            if released {
                if let Some(g) = drop_target {
                    let cur = self.proj.tasks.get(i).map_or(0, |t| t.percent);
                    let target = match g { 0 => 0, 1 if cur > 0 && cur < 100 => cur, 1 => 50, _ => 100 };
                    if target != cur { self.sel = vec![i]; self.actions.push(Action::Percent(target)); }
                }
                self.board_drag = None;
            }
        }
        if groups.iter().all(|g| g.is_empty()) {
            let msg: String = match self.board_people() {
                _ if !self.proj.tasks.iter().any(|t| !t.summary) => "No tasks yet. Add tasks in the Grid view.".into(),
                BoardPeople::Person(u) if !filtering => format!("No cards for {}.", self.proj.res_by_uid(u).map_or("", |r| r.name.as_str())),
                BoardPeople::Nobody if !filtering => "Every task has someone assigned.".into(),
                _ => "No cards match the search.".into(),
            };
            p.text(full.center(), Align2::CENTER_CENTER, msg, rg(15.0), th().ink2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> (Project, NaiveDate) { let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(); (Project::sample(today), today) }

    #[test]
    fn filters_narrow_by_status_person_and_flags() {
        let (p, today) = sample();
        let mut f = GridFilter { status: Some(TaskProgress::Done), ..Default::default() };
        assert!(filter_matches(&p, &f, 1, today), "Define requirements is done"); assert!(!filter_matches(&p, &f, 6, today), "Order furniture is in progress");
        f.status = Some(TaskProgress::InProgress); assert!(!filter_matches(&p, &f, 1, today)); assert!(filter_matches(&p, &f, 6, today));
        let mut f = GridFilter { person: Some(PersonPick::Person("Sam Rivera".into())), ..Default::default() };
        assert!(filter_matches(&p, &f, 6, today), "Order furniture is Sam's"); assert!(!filter_matches(&p, &f, 7, today), "Network design is Jordan's");
        f.person = Some(PersonPick::Nobody); assert!(!filter_matches(&p, &f, 6, today)); assert!(filter_matches(&p, &f, 19, today), "Move complete has no one on it");
        let f = GridFilter { milestone: true, ..Default::default() };
        assert!(filter_matches(&p, &f, 3, today), "Sign lease is a milestone"); assert!(!filter_matches(&p, &f, 2, today));
        let f = GridFilter { notes: true, ..Default::default() };
        assert!(filter_matches(&p, &f, 5, today), "Floor plan has a note"); assert!(!filter_matches(&p, &f, 6, today));
    }

    #[test]
    fn grouping_makes_headings_and_folds_them() {
        let (p, today) = sample();
        let rows = build_grid_rows(&p, "", &GridFilter::default(), false, today, GridGroup::Person, &[], &HashSet::new());
        let leaves = p.tasks.iter().filter(|t| !t.summary).count();
        assert_eq!(rows.iter().filter(|r| matches!(r, GridRow::Task(_))).count(), leaves);
        assert!(rows.iter().any(|r| matches!(r, GridRow::Group { title, .. } if title == "Alex Morgan")));
        let first = rows.iter().find_map(|r| match r { GridRow::Group { key, .. } => Some(key.clone()), _ => None }).expect("a person heading");
        let rows2 = build_grid_rows(&p, "", &GridFilter::default(), false, today, GridGroup::Person, &[], &HashSet::from([first.clone()]));
        assert!(rows2.iter().filter(|r| matches!(r, GridRow::Task(_))).count() < leaves);
        assert!(rows2.iter().any(|r| matches!(r, GridRow::Group { key, .. } if key == &first)));
    }

    #[test]
    fn sorts_by_first_link_then_name() {
        let (p, _) = sample();
        let mut rows: Vec<usize> = (0..p.tasks.len()).collect();
        sort_task_rows(&p, &[GridSort { col: "depends".into(), desc: false }, GridSort { col: "name".into(), desc: true }], &mut rows);
        let first = |i: usize| p.tasks[i].preds.first().and_then(|l| p.index_of_uid(l.pred));
        let mut want: Vec<usize> = (0..p.tasks.len()).collect();
        want.sort_by(|&a, &b| match (first(a), first(b)) {
            (Some(x), Some(y)) => x.cmp(&y).then_with(|| p.tasks[b].name.to_lowercase().cmp(&p.tasks[a].name.to_lowercase())).then(a.cmp(&b)),
            (Some(_), None) => std::cmp::Ordering::Less, (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => p.tasks[b].name.to_lowercase().cmp(&p.tasks[a].name.to_lowercase()).then(a.cmp(&b)),
        });
        assert_eq!(rows, want);
    }
}
