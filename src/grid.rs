//! The Grid view (a clean task list with people, dependencies and due dates)
//! and the Board view (task cards grouped by progress).

use crate::app::*;
use crate::gantt::{scrollbar, CellLook};
use crate::model::Project;
use crate::icons::Icon;
use crate::modern::*;
use chrono::{NaiveDate, NaiveDateTime};
use egui::*;
use std::collections::HashSet;

pub const G_ROW_H: f32 = 40.0;
pub const G_HEAD_H: f32 = 44.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GCol {
    Num,
    Check,
    Name,
    Assigned,
    Depends,
    Duration,
    Effort,
    Remaining,
    Start,
    Finish,
    Pct,
    Custom(u8),
}

impl GCol {
    pub fn key(self) -> String {
        match self {
            GCol::Num => "num".into(),
            GCol::Check => "check".into(),
            GCol::Name => "name".into(),
            GCol::Assigned => "assigned".into(),
            GCol::Depends => "depends".into(),
            GCol::Duration => "duration".into(),
            GCol::Effort => "effort".into(),
            GCol::Remaining => "remaining".into(),
            GCol::Start => "start".into(),
            GCol::Finish => "finish".into(),
            GCol::Pct => "pct".into(),
            GCol::Custom(k) => format!("custom:{k}"),
        }
    }
    pub fn from_key(s: &str) -> Option<GCol> {
        Some(match s {
            "name" => GCol::Name,
            "assigned" => GCol::Assigned,
            "depends" => GCol::Depends,
            "duration" => GCol::Duration,
            "effort" => GCol::Effort,
            "remaining" => GCol::Remaining,
            "start" => GCol::Start,
            "finish" => GCol::Finish,
            "pct" => GCol::Pct,
            _ => GCol::Custom(s.strip_prefix("custom:")?.parse().ok()?),
        })
    }
    pub fn movable(self) -> bool {
        !matches!(self, GCol::Num | GCol::Check | GCol::Name)
    }
    fn right(self) -> bool {
        matches!(self, GCol::Duration | GCol::Effort | GCol::Remaining | GCol::Pct | GCol::Custom(_))
    }
    fn width(self) -> f32 {
        match self {
            GCol::Num => 44.0,
            GCol::Check => 40.0,
            GCol::Name => 300.0,
            GCol::Assigned => 180.0,
            GCol::Depends => 180.0,
            GCol::Duration => 92.0,
            GCol::Effort => 104.0,
            GCol::Remaining => 148.0,
            GCol::Start => 112.0,
            GCol::Finish => 122.0,
            GCol::Pct => 118.0,
            GCol::Custom(_) => 170.0,
        }
    }
    fn edit_col(self) -> Option<Col> {
        Some(match self {
            GCol::Name => Col::Name,
            GCol::Assigned => Col::Res,
            GCol::Depends => Col::Pred,
            GCol::Duration => Col::Duration,
            GCol::Start => Col::Start,
            GCol::Finish => Col::Finish,
            GCol::Pct => Col::Pct,
            GCol::Custom(k) => Col::Custom(k),
            _ => return None,
        })
    }
}

pub fn us_date(d: NaiveDateTime) -> String {
    d.format("%-m/%-d/%Y").to_string()
}

fn hours(h: f64) -> String {
    if h <= 0.0 {
        return String::new();
    }
    let s = if (h - h.round()).abs() < 0.05 { format!("{}", h.round() as i64) } else { format!("{:.1}", h) };
    format!("{} {}", s, if s == "1" { "hour" } else { "hours" })
}

/// Due-date highlight: late (red), today or within a week (yellow).
pub fn due_state(finish: NaiveDateTime, percent: u8, today: NaiveDate) -> Option<(Color32, bool)> {
    if percent >= 100 {
        return None;
    }
    let f = finish.date();
    if f < today {
        Some((th().danger_soft, false))
    } else if f == today {
        Some((th().warn_soft, true))
    } else if (f - today).num_days() <= 7 {
        Some((th().warn_soft, false))
    } else {
        None
    }
}

/// A row the Grid paints: a task, or a heading for a group.
#[derive(Clone, Debug)]
pub enum GridRow {
    Task(usize),
    Group {
        /// Stable key for folding the group shut.
        key: String,
        title: String,
        color: Color32,
        count: usize,
        done: usize,
    },
}

/// Whether task `i` matches the search text (name, people or notes).
pub fn task_matches_text(p: &Project, i: usize, filter: &str) -> bool {
    let q = filter.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let t = &p.tasks[i];
    t.name.to_lowercase().contains(&q)
        || p.resource_names(t).to_lowercase().contains(&q)
        || t.notes.to_lowercase().contains(&q)
        || (0..p.custom_fields.len()).any(|k| p.custom_value(i, k).to_lowercase().contains(&q))
}

/// Whether task `i` passes the Grid's status, due, person and "show only" filters.
pub fn filter_matches(p: &Project, f: &GridFilter, i: usize, today: NaiveDate) -> bool {
    let Some(t) = p.tasks.get(i) else { return false };
    if let Some(status) = f.status {
        let ok = match status {
            TaskProgress::NotStarted => t.percent == 0,
            TaskProgress::InProgress => t.percent > 0 && t.percent < 100,
            TaskProgress::Done => t.percent >= 100,
        };
        if !ok {
            return false;
        }
    }
    if let Some(due) = f.due {
        // "Due" means outstanding work, so completed tasks don't count.
        if t.percent >= 100 {
            return false;
        }
        let finish = t.finish.date();
        let days = (finish - today).num_days();
        let ok = match due {
            DueRange::Overdue => finish < today,
            DueRange::Today => finish == today,
            DueRange::Week => (0..=7).contains(&days),
            DueRange::Month => (0..=30).contains(&days),
        };
        if !ok {
            return false;
        }
    }
    if let Some(person) = &f.person {
        let ok = match person {
            PersonPick::Nobody => t.assignments.is_empty(),
            PersonPick::Person(name) => t.assignments.iter().any(|a| p.res_by_uid(a.res).is_some_and(|r| r.name.eq_ignore_ascii_case(name))),
        };
        if !ok {
            return false;
        }
    }
    if f.critical && !t.critical {
        return false;
    }
    if f.milestone && !t.is_milestone() {
        return false;
    }
    if f.notes && t.notes.trim().is_empty() {
        return false;
    }
    true
}

/// The task rows the outline (and the Gantt) show: matching tasks plus their summary parents,
/// with collapsed summaries folded away.
pub fn visible_task_rows(p: &Project, filter: &str, f: &GridFilter, hide_done: bool, today: NaiveDate) -> Vec<usize> {
    let filtering = !filter.trim().is_empty() || !f.is_empty();
    // "Done" is a deliberate request to see finished work, so it wins over "hide completed".
    let hide_done = hide_done && f.status != Some(TaskProgress::Done);
    if filtering || hide_done {
        // shown tasks plus the summary tasks above them, so the outline still reads
        let n = p.tasks.len();
        let parents = p.parents();
        let mut keep = vec![false; n];
        for i in 0..n {
            let hidden_done = hide_done && p.tasks[i].percent >= 100;
            // Structured filters pick work tasks; a summary only appears above something that
            // matched, never because its own rolled-up dates or empty resource list matched.
            let filter_ok = f.is_empty() || (!p.tasks[i].summary && filter_matches(p, f, i, today));
            if task_matches_text(p, i, filter) && filter_ok && !hidden_done {
                keep[i] = true;
                let mut j = parents[i];
                while let Some(k) = j {
                    keep[k] = true;
                    j = parents[k];
                }
            }
        }
        if filtering {
            return (0..n).filter(|&i| keep[i]).collect();
        }
        // only hiding completed tasks: collapsed summaries still fold their children
        let mut out = vec![];
        let mut hide_below: Option<u32> = None;
        for (i, t) in p.tasks.iter().enumerate() {
            if let Some(l) = hide_below {
                if t.level > l {
                    continue;
                }
                hide_below = None;
            }
            if !keep[i] {
                continue;
            }
            out.push(i);
            if t.collapsed && i + 1 < n && p.tasks[i + 1].level > t.level {
                hide_below = Some(t.level);
            }
        }
        return out;
    }
    let mut out = vec![];
    let mut hide_below: Option<u32> = None;
    for (i, t) in p.tasks.iter().enumerate() {
        if let Some(l) = hide_below {
            if t.level > l {
                continue;
            }
            hide_below = None;
        }
        out.push(i);
        if t.collapsed && i + 1 < p.tasks.len() && p.tasks[i + 1].level > t.level {
            hide_below = Some(t.level);
        }
    }
    out
}

/// Colour of each task's top-level group, so a phase reads as one colour everywhere.
pub fn phase_colors_for(p: &Project) -> Vec<Color32> {
    let mut k = 0usize;
    let mut started = false;
    let top = p.tasks.iter().map(|t| t.level).min().unwrap_or(1);
    p.tasks
        .iter()
        .map(|t| {
            if t.level == top {
                if started {
                    k += 1;
                }
                started = true;
            }
            phase(k)
        })
        .collect()
}

/// Resolve a saved column key (including `custom:<name>`) against a project.
pub fn grid_col_from_key(p: &Project, key: &str) -> Option<GCol> {
    if let Some(name) = key.strip_prefix("custom:") {
        return p.custom_fields.iter().position(|f| f.name == name).map(|k| GCol::Custom(k as u8));
    }
    GCol::from_key(key)
}

enum SortKey {
    Missing,
    Text(String),
    Num(f64),
    Date(NaiveDateTime),
}

impl SortKey {
    fn order(&self, other: &SortKey) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self, other) {
            (SortKey::Missing, SortKey::Missing) => Ordering::Equal,
            // empty values go last, so "No one assigned" and blank custom fields don't lead
            (SortKey::Missing, _) => Ordering::Greater,
            (_, SortKey::Missing) => Ordering::Less,
            (SortKey::Text(a), SortKey::Text(b)) => a.cmp(b),
            (SortKey::Num(a), SortKey::Num(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
            (SortKey::Date(a), SortKey::Date(b)) => a.cmp(b),
            _ => Ordering::Equal,
        }
    }
}

fn sort_key(p: &Project, i: usize, c: GCol, roll: &[(f64, f64)]) -> SortKey {
    let t = &p.tasks[i];
    match c {
        GCol::Name => SortKey::Text(t.name.to_lowercase()),
        GCol::Assigned => t
            .resource_uids()
            .next()
            .and_then(|u| p.res_by_uid(u))
            .map(|r| SortKey::Text(r.name.to_lowercase()))
            .unwrap_or(SortKey::Missing),
        GCol::Depends => t
            .preds
            .first()
            .and_then(|l| p.index_of_uid(l.pred))
            .map(|r| SortKey::Num((r + 1) as f64))
            .unwrap_or(SortKey::Missing),
        GCol::Duration => SortKey::Num(t.duration as f64),
        GCol::Effort => SortKey::Num(roll.get(i).map(|r| r.1).unwrap_or(0.0)),
        GCol::Remaining => SortKey::Num(roll.get(i).map(|r| r.1 * (100.0 - t.percent as f64) / 100.0).unwrap_or(0.0)),
        GCol::Start => SortKey::Date(t.start),
        GCol::Finish => SortKey::Date(t.finish),
        GCol::Pct => SortKey::Num(t.percent as f64),
        GCol::Custom(k) => {
            let v = p.custom_value(i, k as usize).trim().to_string();
            if v.is_empty() {
                SortKey::Missing
            } else if p.custom_fields.get(k as usize).is_some_and(|f| f.numeric) {
                v.replace(',', "").parse::<f64>().map(SortKey::Num).unwrap_or_else(|_| SortKey::Text(v.to_lowercase()))
            } else {
                SortKey::Text(v.to_lowercase())
            }
        }
        GCol::Num | GCol::Check => SortKey::Missing,
    }
}

/// Sort task rows by the saved sort keys; ties keep their outline order.
pub fn sort_task_rows(p: &Project, sorts: &[GridSort], tasks: &mut [usize]) {
    let specs: Vec<(GCol, bool)> = sorts.iter().filter_map(|s| grid_col_from_key(p, &s.col).map(|c| (c, s.desc))).collect();
    if specs.is_empty() {
        return;
    }
    let roll = p.rollup_cost_work();
    tasks.sort_by(|&a, &b| {
        for (c, desc) in &specs {
            let mut ord = sort_key(p, a, *c, &roll).order(&sort_key(p, b, *c, &roll));
            if *desc {
                ord = ord.reverse();
            }
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
        }
        a.cmp(&b)
    });
}

struct GroupBucket {
    key: String,
    title: String,
    color: Color32,
    order: (u8, String, i32),
    tasks: Vec<usize>,
}

/// Build the Grid's rows: filtered tasks, sorted, and optionally grouped. Group headings are
/// rows of their own, so scrolling and hit-testing only have one row model to deal with.
#[allow(clippy::too_many_arguments)]
pub fn build_grid_rows(
    p: &Project,
    filter: &str,
    f: &GridFilter,
    hide_done: bool,
    today: NaiveDate,
    group: GridGroup,
    sorts: &[GridSort],
    closed: &HashSet<String>,
) -> Vec<GridRow> {
    if group == GridGroup::None {
        let mut tasks = visible_task_rows(p, filter, f, hide_done, today);
        sort_task_rows(p, sorts, &mut tasks);
        return tasks.into_iter().map(GridRow::Task).collect();
    }
    // Grouped views show the work itself; summary rows would mostly be empty buckets.
    let hide_done = hide_done && f.status != Some(TaskProgress::Done);
    let mut tasks: Vec<usize> = (0..p.tasks.len())
        .filter(|&i| {
            !p.tasks[i].summary
                && task_matches_text(p, i, filter)
                && filter_matches(p, f, i, today)
                && !(hide_done && p.tasks[i].percent >= 100)
        })
        .collect();
    sort_task_rows(p, sorts, &mut tasks);
    let parents = p.parents();
    let phases = phase_colors_for(p);
    let top_level = p.tasks.iter().map(|t| t.level).min().unwrap_or(1);
    let has_phases = p.tasks.iter().any(|t| t.level == top_level && t.summary);
    let mut buckets: Vec<GroupBucket> = vec![];
    for i in tasks {
        let t = &p.tasks[i];
        let (key, title, color, order) = match group {
            GridGroup::Phase if !has_phases => ("phase:all".into(), "All tasks".into(), th().accent, (0, String::new(), 0)),
            GridGroup::Phase => {
                let mut top = i;
                while let Some(k) = parents[top] {
                    top = k;
                }
                let name = p.tasks[top].name.clone();
                (format!("phase:{}", p.tasks[top].uid), name, phases.get(top).copied().unwrap_or_else(|| th().accent), (0, String::new(), top as i32))
            }
            GridGroup::Person => match t.resource_uids().next().and_then(|u| p.res_by_uid(u)) {
                Some(r) => (format!("person:{}", r.uid), r.name.clone(), avatar_color(&r.name), (0, r.name.to_lowercase(), r.uid as i32)),
                None => ("person:none".into(), "No one assigned".into(), th().ink3, (1, String::new(), 0)),
            },
            GridGroup::Status => {
                let (n, label, col) = if t.percent >= 100 {
                    (2, "Completed", th().success)
                } else if t.percent > 0 {
                    (1, "In progress", th().accent)
                } else {
                    (0, "Not started", th().ink3)
                };
                (format!("status:{n}"), label.into(), col, (0, String::new(), n))
            }
            GridGroup::None => unreachable!(),
        };
        match buckets.iter_mut().find(|b| b.key == key) {
            Some(b) => b.tasks.push(i),
            None => buckets.push(GroupBucket { key, title, color, order, tasks: vec![i] }),
        }
    }
    buckets.sort_by(|a, b| a.order.cmp(&b.order));
    let mut rows = vec![];
    for b in buckets {
        let count = b.tasks.len();
        let done = b.tasks.iter().filter(|&&i| p.tasks[i].percent >= 100).count();
        let shut = closed.contains(&b.key);
        rows.push(GridRow::Group { key: b.key, title: b.title, color: b.color, count, done });
        if !shut {
            rows.extend(b.tasks.into_iter().map(GridRow::Task));
        }
    }
    rows
}

impl PlanApp {
    /// All movable columns (everything after the name) in the user's order, hidden ones included.
    pub fn grid_movable_order(&self) -> Vec<GCol> {
        let mut defaults = vec![
            GCol::Assigned,
            GCol::Depends,
            GCol::Duration,
            GCol::Effort,
            GCol::Remaining,
            GCol::Start,
            GCol::Finish,
            GCol::Pct,
        ];
        for k in 0..self.proj.custom_fields.len().min(255) {
            defaults.push(GCol::Custom(k as u8));
        }
        let mut out: Vec<GCol> = vec![];
        for key in &self.proj.grid_order {
            if let Some(c) = self.col_from_key(key) {
                if defaults.contains(&c) && !out.contains(&c) {
                    out.push(c);
                }
            }
        }
        for c in defaults {
            if !out.contains(&c) {
                out.push(c);
            }
        }
        out
    }

    pub fn grid_col_hidden(&self, c: GCol) -> bool {
        let key = self.col_key(c);
        self.proj.grid_hidden.iter().any(|k| *k == key || GCol::from_key(k) == Some(c))
    }

    /// Key of a column for saving; custom columns are named so the setting fits any file with that column.
    pub fn col_key(&self, c: GCol) -> String {
        match c {
            GCol::Custom(k) => match self.proj.custom_fields.get(k as usize) {
                Some(f) => format!("custom:{}", f.name),
                None => c.key(),
            },
            _ => c.key(),
        }
    }

    pub fn col_from_key(&self, key: &str) -> Option<GCol> {
        if let Some(name) = key.strip_prefix("custom:") {
            if let Some(k) = self.proj.custom_fields.iter().position(|f| f.name == name) {
                return Some(GCol::Custom(k as u8));
            }
        }
        GCol::from_key(key)
    }

    /// Remember the column layout for every project (also kept in PlanDeck files).
    fn remember_columns(&mut self) {
        self.prefs.grid_order = self.proj.grid_order.clone();
        self.prefs.grid_hidden = self.proj.grid_hidden.clone();
        self.prefs.table_order = self.table_order.clone();
        self.save_prefs();
    }

    pub fn grid_columns(&self) -> Vec<GCol> {
        let mut v = vec![GCol::Num, GCol::Check, GCol::Name];
        let simple = self.simple();
        v.extend(self.grid_movable_order().into_iter().filter(|c| !self.grid_col_hidden(*c) && !(simple && matches!(c, GCol::Effort | GCol::Remaining))));
        v
    }

    /// Microsoft Project's name for a Grid column (shown when Simple mode uses everyday words).
    pub fn gcol_project_name(&self, c: GCol) -> &'static str {
        match c {
            GCol::Assigned => "Resource Names",
            GCol::Depends => "Predecessors",
            GCol::Duration => "Duration",
            GCol::Effort => "Work",
            GCol::Remaining => "Remaining Work",
            GCol::Start => "Start",
            GCol::Finish => "Finish",
            GCol::Pct => "% Complete",
            _ => "",
        }
    }

    /// Put column `c` at position `to` among the visible movable columns.
    pub fn move_grid_column(&mut self, c: GCol, to: usize) {
        let order = self.grid_movable_order();
        let mut visible: Vec<GCol> = order.iter().copied().filter(|x| *x != c && !self.grid_col_hidden(*x)).collect();
        let hidden: Vec<GCol> = order.iter().copied().filter(|x| *x != c && self.grid_col_hidden(*x)).collect();
        let old = order.iter().copied().filter(|x| !self.grid_col_hidden(*x)).position(|x| x == c);
        visible.insert(to.min(visible.len()), c);
        visible.extend(hidden);
        self.proj.grid_order = visible.iter().map(|x| self.col_key(*x)).collect();
        self.remember_columns();
        if old != Some(to) {
            self.status = format!("Moved the \"{}\" column.", self.gcol_title(c));
        }
    }

    pub fn show_grid_column(&mut self, c: GCol, show: bool) {
        let key = self.col_key(c);
        self.proj.grid_hidden.retain(|k| *k != key && GCol::from_key(k) != Some(c));
        if !show {
            self.proj.grid_hidden.push(key);
            self.status = format!("Hid the \"{}\" column. Show it again with the Columns button at the top-left of the grid.", self.gcol_title(c));
        }
        self.remember_columns();
    }

    /// Width the Grid gives column `c`: the person's choice, or its natural width.
    pub fn grid_col_width(&self, c: GCol) -> f32 {
        self.grid_col_width_override(c).unwrap_or_else(|| c.width())
    }

    /// The width the person set for column `c`, if they changed it.
    pub fn grid_col_width_override(&self, c: GCol) -> Option<f32> {
        self.prefs.grid_widths.get(&self.col_key(c)).copied()
    }

    /// Set a Grid column's width. The caller saves the settings when a drag ends.
    pub fn set_grid_col_width(&mut self, c: GCol, w: f32) {
        self.prefs.grid_widths.insert(self.col_key(c), w.clamp(44.0, 900.0));
    }

    fn text_width(ctx: &Context, text: &str, font: FontId) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::BLACK).size().x)
    }

    /// How wide `c` must be to show its header and every value in the rows on screen.
    fn grid_auto_width(&self, c: GCol, ctx: &Context) -> f32 {
        let m = |text: &str, font: FontId| PlanApp::text_width(ctx, text, font);
        let simple = self.simple();
        // Leave room for the header's sort arrow and the menu chevron.
        let mut w = m(&self.gcol_title(c), rg(14.0)) + if c == GCol::Name { 60.0 } else { 44.0 };
        let roll = match c {
            GCol::Effort | GCol::Remaining => self.proj.rollup_cost_work(),
            _ => vec![],
        };
        for i in self.grid_task_rows() {
            let t = &self.proj.tasks[i];
            let font = if t.summary { sb(15.0) } else { rg(15.0) };
            let need = match c {
                GCol::Num | GCol::Check => 34.0,
                GCol::Name => {
                    let indent = (t.level as f32 - 1.0) * 22.0;
                    // room for the outline chevron, milestone diamond or notes icon
                    30.0 + indent + m(&t.name, font) + 36.0
                }
                GCol::Assigned => {
                    let names: Vec<&str> =
                        t.resource_uids().filter_map(|u| self.proj.res_by_uid(u)).map(|r| r.name.as_str()).collect();
                    match names.len() {
                        0 => 0.0,
                        1 => 42.0 + m(names[0], font) + 10.0,
                        // several people are stacked as avatars, so only their count matters
                        n => 32.0 * n as f32 + 18.0,
                    }
                }
                GCol::Depends => {
                    let preds: Vec<usize> = t.preds.iter().filter_map(|l| self.proj.index_of_uid(l.pred)).map(|r| r + 1).collect();
                    let mut need = 14.0;
                    for id in &preds {
                        let label = if simple && preds.len() == 1 {
                            crate::easy::short_name(&self.proj.tasks[id - 1].name)
                        } else {
                            id.to_string()
                        };
                        need += (m(&label, rg(14.0)) + 16.0).max(28.0) + 6.0;
                    }
                    if preds.is_empty() { 0.0 } else { need }
                }
                GCol::Duration => m(&self.proj.fmt_dur(t.duration), font) + 24.0,
                GCol::Effort => m(&hours(roll.get(i).map(|r| r.1).unwrap_or(0.0)), font) + 32.0,
                GCol::Remaining => m(&hours(roll.get(i).map(|r| r.1 * (100.0 - t.percent as f64) / 100.0).unwrap_or(0.0)), font) + 32.0,
                GCol::Start => {
                    let label = if simple { crate::easy::friendly_date(t.start.date(), self.today) } else { us_date(t.start) };
                    m(&label, font) + 24.0
                }
                GCol::Finish => {
                    let label = if simple { crate::easy::friendly_date(t.finish.date(), self.today) } else { us_date(t.finish) };
                    m(&label, font) + 32.0
                }
                GCol::Pct => m(&format!("{}%", t.percent), font) + 32.0,
                GCol::Custom(k) => m(&self.proj.custom_value(i, k as usize), font) + 32.0,
            };
            w = w.max(need);
        }
        w.clamp(if c == GCol::Name { 140.0 } else { 60.0 }, 900.0)
    }

    /// Widen one Grid column just enough for everything it shows.
    pub fn auto_fit_grid_column(&mut self, c: GCol, ctx: &Context) {
        let w = self.grid_auto_width(c, ctx);
        self.set_grid_col_width(c, w);
        self.save_prefs();
        self.status = format!("Auto-fit the \"{}\" column.", self.gcol_title(c));
    }

    /// Widen every visible Grid column just enough for everything it shows.
    pub fn auto_fit_grid_columns(&mut self, ctx: &Context) {
        let widths: Vec<(GCol, f32)> = self
            .grid_columns()
            .into_iter()
            .filter(|c| *c == GCol::Name || c.movable())
            .map(|c| (c, self.grid_auto_width(c, ctx)))
            .collect();
        for (c, w) in widths {
            self.set_grid_col_width(c, w);
        }
        self.save_prefs();
        self.status = "Auto-fit all columns.".into();
    }

    pub fn gcol_title(&self, c: GCol) -> String {
        if self.simple() {
            match c {
                GCol::Assigned => return "Who".into(),
                GCol::Depends => return "Comes after".into(),
                GCol::Duration => return "Length".into(),
                GCol::Pct => return "Done".into(),
                _ => {}
            }
        }
        match c {
            GCol::Num | GCol::Check => String::new(),
            GCol::Name => "Name".into(),
            GCol::Assigned => "Assigned to".into(),
            GCol::Depends => "Depends on (before)".into(),
            GCol::Duration => "Duration".into(),
            GCol::Effort => "Effort".into(),
            GCol::Remaining => "Effort remaining".into(),
            GCol::Start => "Start".into(),
            GCol::Finish => "Finish".into(),
            GCol::Pct => "% complete".into(),
            GCol::Custom(k) => self.col_title(Col::Custom(k)),
        }
    }

    /// The Grid's current rows: groups, task rows, and nothing hidden.
    pub fn grid_rows(&self) -> Vec<GridRow> {
        build_grid_rows(
            &self.proj,
            &self.filter,
            &self.grid_filter,
            self.prefs.hide_done,
            self.today,
            self.prefs.grid_group,
            &self.prefs.grid_sort,
            &self.grid_groups_closed,
        )
    }

    /// The tasks the Grid shows, in row order (group headings left out).
    pub fn grid_task_rows(&self) -> Vec<usize> {
        self.grid_rows()
            .into_iter()
            .filter_map(|r| match r {
                GridRow::Task(i) => Some(i),
                GridRow::Group { .. } => None,
            })
            .collect()
    }

    pub fn grid_filter_active(&self) -> bool {
        !self.grid_filter.is_empty()
    }

    /// A short description of the active filters ("Overdue · Sam · Critical").
    pub fn grid_filter_summary(&self) -> String {
        let f = &self.grid_filter;
        let mut parts: Vec<String> = vec![];
        if let Some(s) = f.status {
            parts.push(s.label().into());
        }
        if let Some(d) = f.due {
            parts.push(d.label().into());
        }
        if let Some(p) = &f.person {
            parts.push(p.label());
        }
        if f.critical {
            parts.push("Critical path".into());
        }
        if f.milestone {
            parts.push("Milestones".into());
        }
        if f.notes {
            parts.push("With notes".into());
        }
        parts.join(" · ")
    }

    pub fn grid_sort_specs(&self) -> Vec<(GCol, bool)> {
        self.prefs
            .grid_sort
            .iter()
            .filter_map(|s| grid_col_from_key(&self.proj, &s.col).map(|c| (c, s.desc)))
            .collect()
    }

    /// Where column `c` sits in the sort (0 first), and whether it is descending.
    pub fn grid_sort_pos(&self, c: GCol) -> Option<(usize, bool)> {
        let key = self.col_key(c);
        self.prefs.grid_sort.iter().position(|s| s.col == key).map(|k| (k, self.prefs.grid_sort[k].desc))
    }

    pub fn grid_sort_summary(&self) -> Option<String> {
        let specs = self.grid_sort_specs();
        if specs.is_empty() {
            return None;
        }
        let mut names: Vec<String> = specs
            .iter()
            .take(2)
            .map(|(c, desc)| format!("{} {}", self.gcol_title(*c), if *desc { "↓" } else { "↑" }))
            .collect();
        if specs.len() > 2 {
            names.push(format!("+{}", specs.len() - 2));
        }
        Some(names.join(", "))
    }

    pub fn grid_group_summary(&self) -> Option<String> {
        (self.prefs.grid_group != GridGroup::None).then(|| self.prefs.grid_group.label().to_string())
    }

    /// The key of the group task `i` would sit in, for opening it back up.
    pub fn grid_group_key(&self, i: usize) -> Option<String> {
        let t = self.proj.tasks.get(i)?;
        Some(match self.prefs.grid_group {
            GridGroup::None => return None,
            GridGroup::Phase => {
                let parents = self.proj.parents();
                let mut top = i;
                while let Some(k) = parents[top] {
                    top = k;
                }
                format!("phase:{}", self.proj.tasks[top].uid)
            }
            GridGroup::Person => match t.resource_uids().next().and_then(|u| self.proj.res_by_uid(u)) {
                Some(r) => format!("person:{}", r.uid),
                None => "person:none".into(),
            },
            GridGroup::Status => {
                let n = if t.percent >= 100 { 2 } else if t.percent > 0 { 1 } else { 0 };
                format!("status:{n}")
            }
        })
    }

    /// Something other than the outline is shaping the Grid.
    pub fn grid_view_active(&self) -> bool {
        self.grid_filter_active() || !self.grid_sort_specs().is_empty() || self.prefs.grid_group != GridGroup::None
    }

    /// Clear the search box and the Grid's structured filters, leaving sort and grouping alone.
    pub fn clear_grid_filters(&mut self) {
        self.filter.clear();
        self.grid_filter = GridFilter::default();
        self.grid_scroll_y = 0.0;
        self.status = "Filters cleared".into();
    }

    /// Back to the plain outline: no filters, sort or grouping.
    pub fn reset_grid_view(&mut self) {
        self.filter.clear();
        self.grid_filter = GridFilter::default();
        self.prefs.grid_sort.clear();
        self.prefs.grid_group = GridGroup::None;
        self.grid_groups_closed.clear();
        self.grid_scroll_y = 0.0;
        self.grid_scroll_x = 0.0;
        self.save_prefs();
        self.status = "Filters, sort and grouping cleared".into();
    }

    /// Keep the current Grid filters, sort and grouping under a name.
    pub fn save_grid_view(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let view = SavedView {
            name: name.to_string(),
            filter: self.filter.clone(),
            grid_filter: self.grid_filter.clone(),
            sort: self.prefs.grid_sort.clone(),
            group: self.prefs.grid_group,
        };
        if let Some(old) = self.prefs.saved_views.iter_mut().find(|v| v.name.eq_ignore_ascii_case(name)) {
            *old = view;
        } else {
            self.prefs.saved_views.push(view);
        }
        self.save_prefs();
        self.status = format!("Saved the view \"{name}\"");
    }

    pub fn apply_saved_view(&mut self, k: usize) {
        let Some(v) = self.prefs.saved_views.get(k).cloned() else { return };
        self.filter = v.filter;
        self.grid_filter = v.grid_filter;
        self.prefs.grid_sort = v.sort;
        self.prefs.grid_group = v.group;
        self.grid_groups_closed.clear();
        self.grid_scroll_y = 0.0;
        self.grid_scroll_x = 0.0;
        self.sel.clear();
        self.edit = None;
        self.view = View::Grid;
        self.save_prefs();
        self.status = format!("View: {}", v.name);
    }

    pub fn delete_saved_view(&mut self, k: usize) {
        if k < self.prefs.saved_views.len() {
            let name = self.prefs.saved_views.remove(k).name;
            self.save_prefs();
            self.status = format!("Deleted the view \"{name}\"");
        }
    }

    /// Sort by `c`. With `add`, keep the existing sort and append this column instead.
    pub fn sort_grid_column(&mut self, c: GCol, desc: bool, add: bool) {
        let key = self.col_key(c);
        if add {
            if let Some(s) = self.prefs.grid_sort.iter_mut().find(|s| s.col == key) {
                s.desc = desc;
            } else {
                self.prefs.grid_sort.push(GridSort { col: key, desc });
            }
        } else {
            self.prefs.grid_sort = vec![GridSort { col: key, desc }];
        }
        self.grid_scroll_y = 0.0;
        self.save_prefs();
        self.status = format!(
            "Sorted by {}{}. The sort is in the Sort menu.",
            self.gcol_title(c),
            if desc { " (reverse)" } else { "" }
        );
    }

    pub fn remove_grid_sort(&mut self, c: GCol) {
        let key = self.col_key(c);
        self.prefs.grid_sort.retain(|s| s.col != key);
        self.grid_scroll_y = 0.0;
        self.save_prefs();
        self.status = format!("No longer sorted by {}", self.gcol_title(c));
    }

    pub fn reverse_grid_sort(&mut self, c: GCol) {
        let key = self.col_key(c);
        if let Some(s) = self.prefs.grid_sort.iter_mut().find(|s| s.col == key) {
            s.desc = !s.desc;
            self.grid_scroll_y = 0.0;
            self.save_prefs();
            self.status = format!("Sorted by {} the other way", self.gcol_title(c));
        }
    }

    pub fn clear_grid_sort(&mut self) {
        if self.prefs.grid_sort.is_empty() {
            return;
        }
        self.prefs.grid_sort.clear();
        self.grid_scroll_y = 0.0;
        self.save_prefs();
        self.status = "Back to outline order".into();
    }

    pub fn grid_view(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let sb_w = 10.0;
        // A thin strip above the table says what is filtering, sorting or grouping the Grid.
        let bar_h = if self.grid_view_active() { 38.0 } else { 0.0 };
        let area = Rect::from_min_max(
            pos2(full.left() + 14.0, full.top() + bar_h),
            pos2(full.right() - sb_w - 2.0, full.bottom() - sb_w),
        );
        let cols = self.grid_columns();
        let rows = self.grid_rows();
        let n = self.proj.tasks.len();

        // column geometry: number, check and name stay put; the rest scroll sideways
        let frozen_fixed = self.grid_col_width(GCol::Num) + self.grid_col_width(GCol::Check);
        let rest: f32 = cols.iter().filter(|c| !matches!(c, GCol::Num | GCol::Check | GCol::Name)).map(|c| self.grid_col_width(*c)).sum();
        // on a phone the name column gives up room so the other columns can scroll into view
        let min_name = if self.compact { (area.width() - frozen_fixed - 110.0).clamp(130.0, 300.0) } else { 300.0 };
        // a width the person chose (drag or auto-fit) wins; otherwise the name column shares the room
        let name_w = match self.grid_col_width_override(GCol::Name) {
            Some(w) => w.clamp(140.0, (area.width() - frozen_fixed - 100.0).max(140.0)),
            None => (area.width() - frozen_fixed - rest).clamp(min_name, 460.0),
        };
        let frozen_right = area.left() + frozen_fixed + name_w;
        let scroll_view = (area.right() - frozen_right).max(50.0);
        let max_sx = (rest - scroll_view).max(0.0);

        let body = Rect::from_min_max(pos2(area.left(), area.top() + G_HEAD_H), area.max);
        let content_h = (rows.len() as f32 + 2.0) * G_ROW_H;
        let task_pos = |i: usize| rows.iter().position(|r| matches!(r, GridRow::Task(x) if *x == i));
        let row_task = |k: usize| {
            rows.get(k).and_then(|r| match r {
                GridRow::Task(i) => Some(*i),
                GridRow::Group { .. } => None,
            })
        };

        // scrolling
        let ctx = ui.ctx().clone();
        if let Some(hp) = ctx.pointer_hover_pos() {
            if full.contains(hp) && self.dialog.is_none() && self.menu.is_none() && self.palette.is_none() {
                let (d, shift) = ctx.input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
                if shift {
                    self.grid_scroll_x -= d.y + d.x;
                } else {
                    self.grid_scroll_y -= d.y;
                    self.grid_scroll_x -= d.x;
                }
            }
        }
        if let Some(r) = self.pending_scroll_to.take() {
            if let Some(k) = task_pos(r) {
                let y = k as f32 * G_ROW_H;
                if y < self.grid_scroll_y {
                    self.grid_scroll_y = y;
                } else if y + G_ROW_H > self.grid_scroll_y + body.height() {
                    self.grid_scroll_y = y + G_ROW_H - body.height();
                }
            }
        }
        self.grid_scroll_y = self.grid_scroll_y.clamp(0.0, (content_h - body.height()).max(0.0));
        self.grid_scroll_x = self.grid_scroll_x.clamp(0.0, max_sx);

        let mut col_x: Vec<(GCol, f32, f32)> = vec![];
        let mut x = area.left();
        let mut sx = frozen_right - self.grid_scroll_x;
        for &c in &cols {
            match c {
                GCol::Num | GCol::Check => {
                    let w = self.grid_col_width(c);
                    col_x.push((c, x, w));
                    x += w;
                }
                GCol::Name => {
                    col_x.push((c, x, name_w));
                    x += name_w;
                }
                _ => {
                    let w = self.grid_col_width(c);
                    col_x.push((c, sx, w));
                    sx += w;
                }
            }
        }
        let frozen_clip = Rect::from_min_max(pos2(area.left(), full.top()), pos2(frozen_right, area.bottom()));
        let scroll_clip = Rect::from_min_max(pos2(frozen_right, full.top()), pos2(area.right(), area.bottom()));
        let clip_for = |c: GCol| if matches!(c, GCol::Num | GCol::Check | GCol::Name) { frozen_clip } else { scroll_clip };

        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0.0, th().surface);

        // ---- what is shaping the view: filter, sort and group chips ----
        if bar_h > 0.0 {
            let mut chips: Vec<(String, Menu)> = vec![];
            if self.grid_filter_active() {
                chips.push((format!("Filter · {}", self.grid_filter_summary()), Menu::Filter));
            }
            if let Some(s) = self.grid_sort_summary() {
                chips.push((format!("Sort · {s}"), Menu::Sort));
            }
            if let Some(g) = self.grid_group_summary() {
                chips.push((format!("Group · {g}"), Menu::Group));
            }
            let mut open: Option<(Menu, Pos2)> = None;
            let mut reset = false;
            let mut save = false;
            let mut x = full.left() + 14.0;
            let chip_limit = full.right() - 12.0 - 170.0;
            {
                let mut draw_chip = |ui: &mut Ui, x: &mut f32, label: &str, menu: Menu| {
                    let room = chip_limit - *x;
                    if room < 90.0 {
                        return;
                    }
                    let g = trunc(&painter, label, md(12.5), th().accent_ink, (room - 28.0).clamp(60.0, 320.0));
                    let w = g.size().x + 28.0;
                    let r = Rect::from_min_size(pos2(*x, full.top() + 5.0), vec2(w, 28.0));
                    let resp = ui.interact(r, Id::new(("grid_chip", label)), Sense::click()).on_hover_text("Click to change this");
                    if resp.hovered() {
                        painter.rect_filled(r, 8.0, mix(th().accent_soft, th().accent, 0.12));
                    } else {
                        painter.rect_filled(r, 8.0, th().accent_soft);
                    }
                    painter.galley(pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0), g, th().accent_ink);
                    if resp.clicked() {
                        open = Some((menu, pos2(r.left(), r.bottom() + 4.0)));
                    }
                    *x += w + 8.0;
                };
                for (label, menu) in chips {
                    draw_chip(ui, &mut x, &label, menu);
                }
                // right-hand controls
                let mut right = full.right() - 12.0;
                for (label, id, is_save) in [("Reset view", "grid_clear_view", false), ("Save view", "grid_save_view", true)] {
                    let g = painter.layout_no_wrap(label.to_string(), md(12.5), th().ink2);
                    let w = g.size().x + 20.0;
                    let r = Rect::from_min_size(pos2(right - w, full.top() + 5.0), vec2(w, 28.0));
                    let resp = ui.interact(r, Id::new(id), Sense::click());
                    if resp.hovered() {
                        painter.rect_filled(r, 8.0, th().hover);
                    }
                    painter.galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, th().ink2);
                    if resp.clicked() {
                        if is_save {
                            save = true;
                        } else {
                            reset = true;
                        }
                    }
                    right -= w + 4.0;
                }
            }
            painter.line_segment([pos2(full.left(), full.top() + bar_h), pos2(full.right(), full.top() + bar_h)], Stroke::new(1.0, th().line));
            if let Some((m, at)) = open {
                self.toggle_menu(m, at);
            }
            if reset {
                self.actions.push(Action::ResetGridView);
            }
            if save {
                self.actions.push(Action::SaveGridView);
            }
        }

        painter.line_segment([pos2(area.left(), body.top()), pos2(area.right(), body.top())], Stroke::new(1.0, th().line));

        // ---- moving columns: drag a header, or click it for a menu ----
        let head_top = area.top();
        for &(c, cx, cw) in &col_x {
            if !c.movable() {
                continue;
            }
            // leave the right edge to the resize handle, and the left to the previous one
            let hr = Rect::from_min_max(pos2(cx + 4.0, head_top), pos2(cx + cw - 5.0, head_top + G_HEAD_H)).intersect(scroll_clip);
            if hr.width() < 4.0 {
                continue;
            }
            let r = ui.interact(hr, Id::new(("grid_head", c.key())), Sense::click_and_drag());
            let pn = self.gcol_project_name(c);
            let r = if self.simple() && !pn.is_empty() && pn != self.gcol_title(c) && self.col_drag.is_none() {
                r.on_hover_text(format!("Called \"{pn}\" in Microsoft Project. Drag to move, click for options."))
            } else {
                r
            };
            if r.hovered() && self.col_drag.is_none() {
                painter.with_clip_rect(hr).rect_filled(hr.shrink2(vec2(2.0, 6.0)), 3.0, th().hover);
                ctx.set_cursor_icon(CursorIcon::Grab);
            }
            if r.drag_started() {
                self.col_drag = Some(c);
                self.menu = None;
            }
            if r.clicked() {
                self.toggle_menu(Menu::Column(c), pos2(cx, head_top + G_HEAD_H));
            }
        }
        // "Columns" button in the empty top-left corner, and the Name header: show or hide columns
        {
            let corner = Rect::from_min_size(pos2(area.left(), head_top), vec2(frozen_fixed, G_HEAD_H));
            let name_head = col_x
                .iter()
                .find(|x| x.0 == GCol::Name)
                .map(|&(_, cx, cw)| Rect::from_min_size(pos2(cx, head_top), vec2((cw - 5.0).max(1.0), G_HEAD_H)));
            let open = matches!(self.menu, Some((Menu::Columns, _)));
            let r = ui.interact(corner, Id::new("grid_columns_btn"), Sense::click()).on_hover_text("Show or hide columns");
            let btn = Rect::from_center_size(corner.center(), vec2(48.0, 30.0));
            if r.hovered() || open {
                painter.rect_filled(btn, 6.0, th().hover);
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            let col = if open { th().accent } else { th().ink2 };
            crate::icons::draw(&painter, Icon::Sheet, pos2(btn.center().x - 6.0, btn.center().y), 15.0, col);
            chevron_down(&painter, pos2(btn.center().x + 12.0, btn.center().y + 1.0), 4.0, col);
            let mut clicked = r.clicked();
            if let Some(nr) = name_head {
                let nr = nr.intersect(frozen_clip);
                let nresp = ui.interact(nr, Id::new("grid_head_name"), Sense::click()).on_hover_text("Show or hide columns");
                if nresp.hovered() && self.col_drag.is_none() {
                    painter.with_clip_rect(nr).rect_filled(nr.shrink2(vec2(2.0, 6.0)), 3.0, th().hover);
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                clicked |= nresp.clicked();
            }
            if clicked {
                self.toggle_menu(Menu::Columns, pos2(area.left(), head_top + G_HEAD_H));
            }
        }
        // header labels, painted after the hover highlight so it never covers them
        for &(c, cx, cw) in &col_x {
            let title = self.gcol_title(c);
            if title.is_empty() {
                continue;
            }
            let hp = painter.with_clip_rect(Rect::from_min_max(pos2(cx, area.top()), pos2(cx + cw, area.top() + G_HEAD_H)).intersect(clip_for(c)));
            let cy = area.top() + G_HEAD_H / 2.0;
            let g = trunc(&hp, &title, rg(14.0), th().ink2, cw - 34.0);
            let gw = g.size().x;
            let tx = if c.right() { cx + cw - 16.0 - gw - 14.0 } else if c == GCol::Name { cx + 30.0 } else { cx + 8.0 };
            put(&hp, pos2(tx, cy), g, th().ink2);
            if let Some((k, desc)) = self.grid_sort_pos(c) {
                let label = if self.prefs.grid_sort.len() > 1 {
                    format!("{}{}", if desc { "▼" } else { "▲" }, k + 1)
                } else {
                    if desc { "▼" } else { "▲" }.to_string()
                };
                let sg = hp.layout_no_wrap(label, sb(10.0), th().accent);
                let ax = (tx + gw + 8.0).min(cx + cw - sg.size().x - 6.0);
                hp.galley(pos2(ax, cy - sg.size().y / 2.0), sg, th().accent);
            } else {
                chevron_down(&hp, pos2(tx + gw + 10.0, cy + 1.0), 4.0, th().ink2);
            }
        }
        // ---- resizing columns: drag an edge, or double-click it to fit the contents ----
        for &(c, cx, cw) in &col_x {
            if c != GCol::Name && !c.movable() {
                continue;
            }
            let edge = cx + cw;
            let hr = Rect::from_min_max(pos2(edge - 5.0, head_top), pos2(edge + 5.0, head_top + G_HEAD_H));
            let hr = hr.intersect(clip_for(c));
            if hr.width() < 2.0 {
                continue;
            }
            let r = ui
                .interact(hr, Id::new(("grid_resize", c.key())), Sense::click_and_drag())
                .on_hover_text("Drag to resize · double-click to auto-fit");
            if r.hovered() || r.dragged() {
                ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                painter.line_segment([pos2(edge, head_top + 8.0), pos2(edge, head_top + G_HEAD_H - 8.0)], Stroke::new(1.5, th().accent));
            }
            if r.double_clicked() {
                self.auto_fit_grid_column(c, &ctx);
            } else if r.dragged() {
                self.set_grid_col_width(c, cw + r.drag_delta().x);
            }
            if r.drag_stopped() {
                self.save_prefs();
            }
        }
        if let Some(dc) = self.col_drag {
            let (ptr, released, down) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.any_released(), i.pointer.primary_down()));
            let movable: Vec<(GCol, f32, f32)> = col_x.iter().copied().filter(|x| x.0.movable()).collect();
            if let Some(pp) = ptr {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                let others: Vec<&(GCol, f32, f32)> = movable.iter().filter(|x| x.0 != dc).collect();
                let target = others.iter().filter(|x| x.1 + x.2 / 2.0 < pp.x).count();
                // insertion marker
                let gap_x = if target == 0 { others.first().map(|x| x.1).unwrap_or(frozen_right) } else { others[target - 1].1 + others[target - 1].2 };
                let gap_x = gap_x.clamp(frozen_right, area.right());
                let lp = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("col_drag")));
                lp.line_segment([pos2(gap_x, head_top + 4.0), pos2(gap_x, area.bottom())], Stroke::new(2.0, th().accent));
                let title = self.gcol_title(dc);
                let g = lp.layout_no_wrap(title, rg(14.0), th().ink);
                let ghost = Rect::from_min_size(pos2(pp.x - 20.0, head_top + 6.0), vec2(g.size().x + 24.0, G_HEAD_H - 12.0));
                lp.rect_filled(ghost, 6.0, th().raised);
                lp.rect_stroke(ghost, 4.0, Stroke::new(1.5, th().accent), StrokeKind::Inside);
                lp.galley(pos2(ghost.left() + 12.0, ghost.center().y - g.size().y / 2.0), g, th().ink);
                // scroll sideways near the edges
                if pp.x > area.right() - 40.0 {
                    self.grid_scroll_x = (self.grid_scroll_x + 10.0).min(max_sx);
                } else if pp.x < frozen_right + 30.0 {
                    self.grid_scroll_x = (self.grid_scroll_x - 10.0).max(0.0);
                }
                ctx.request_repaint();
                if released || !down {
                    self.actions.push(Action::MoveColumn(dc, target));
                    self.col_drag = None;
                }
            } else if released || !down {
                self.col_drag = None;
            }
        }

        // rows
        let bp = painter.with_clip_rect(body);
        let hover = ctx.pointer_hover_pos().filter(|p| body.contains(*p) && self.menu.is_none());
        let first = (self.grid_scroll_y / G_ROW_H).floor().max(0.0) as usize;
        let count = (body.height() / G_ROW_H).ceil() as usize + 2;
        let roll = self.proj.rollup_cost_work();
        let today = self.today;
        let simple = self.simple();
        let editing_row = self.edit.as_ref().filter(|e| !e.resource).map(|e| e.row);
        for k in first..(first + count).min(rows.len() + 1) {
            let y = body.top() + k as f32 * G_ROW_H - self.grid_scroll_y;
            let row = Rect::from_min_max(pos2(area.left(), y), pos2(area.right(), y + G_ROW_H));
            if k == rows.len() {
                // "add new task" row
                let hovered = hover.map(|p| row.contains(p)).unwrap_or(false);
                if hovered {
                    bp.rect_filled(row, 0.0, th().hover);
                }
                if editing_row != Some(n) {
                    let x0 = area.left() + frozen_fixed + 30.0;
                    let c = pos2(x0 - 16.0, row.center().y);
                    bp.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], Stroke::new(1.4, th().accent));
                    bp.line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)], Stroke::new(1.4, th().accent));
                    bp.text(pos2(x0, row.center().y), Align2::LEFT_CENTER, "Add new task", rg(14.5), th().ink2);
                }
                continue;
            }
            let i = match &rows[k] {
                GridRow::Task(i) => *i,
                GridRow::Group { key, title, color, count, done } => {
                    let hovered = hover.map(|p| row.contains(p)).unwrap_or(false);
                    bp.rect_filled(row, 0.0, if hovered { th().hover } else { th().sunken });
                    bp.line_segment([pos2(area.left(), row.top()), pos2(area.right(), row.top())], Stroke::new(1.0, th().line_strong));
                    bp.line_segment([pos2(area.left(), row.bottom()), pos2(area.right(), row.bottom())], Stroke::new(1.0, th().line));
                    let shut = self.grid_groups_closed.contains(key);
                    if shut {
                        chevron_right(&bp, pos2(row.left() + 14.0, row.center().y), 5.0, th().ink2);
                    } else {
                        chevron_down(&bp, pos2(row.left() + 14.0, row.center().y), 5.5, th().ink2);
                    }
                    bp.circle_filled(pos2(row.left() + 30.0, row.center().y), 4.0, *color);
                    let g = trunc(&bp, title, sb(13.5), th().ink, (row.width() - 190.0).max(60.0));
                    put(&bp, pos2(row.left() + 42.0, row.center().y), g, th().ink);
                    let right = if *done > 0 {
                        format!("{} of {} done", done, count)
                    } else {
                        format!("{} task{}", count, if *count == 1 { "" } else { "s" })
                    };
                    bp.text(pos2(row.right() - 16.0, row.center().y), Align2::RIGHT_CENTER, right, md(12.0), th().ink2);
                    if hovered {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    continue;
                }
            };
            let t = &self.proj.tasks[i];
            let selected = self.sel.contains(&i);
            let hovered = hover.map(|p| row.contains(p)).unwrap_or(false);
            if selected && self.sel.len() > 1 {
                bp.rect_filled(row, 0.0, th().accent_soft);
            } else if hovered || editing_row == Some(i) {
                bp.rect_filled(row, 0.0, th().hover);
            }
            bp.line_segment([pos2(area.left(), row.bottom()), pos2(area.right(), row.bottom())], Stroke::new(1.0, th().line));
            let done = t.percent >= 100;
            let bold = t.summary;
            let font = |s: f32| if bold { sb(s) } else { rg(s) };
            let edit_here = editing_row == Some(i);
            let edit_col = self.edit.as_ref().filter(|_| edit_here).map(|e| e.col);
            for &(c, cx, cw) in &col_x {
                if c != GCol::Name && edit_col.is_some() && c.edit_col() == edit_col {
                    continue; // the editor box draws this cell
                }
                let cell = Rect::from_min_max(pos2(cx, y), pos2(cx + cw, y + G_ROW_H));
                let p = bp.with_clip_rect(cell.intersect(clip_for(c)).intersect(body));
                let cy = cell.center().y;
                let right_text = |text: &str, f: FontId| {
                    if !text.is_empty() {
                        let g = trunc(&p, text, f, th().ink, cw - 20.0);
                        let w = g.size().x;
                        put(&p, pos2(cell.right() - 16.0 - w, cy), g, th().ink);
                    }
                };
                match c {
                    GCol::Num => {
                        p.text(pos2(cell.center().x, cy), Align2::CENTER_CENTER, (i + 1).to_string(), rg(14.0), th().ink);
                    }
                    GCol::Check => {
                        let cc = pos2(cell.center().x, cy);
                        if done {
                            p.circle_filled(cc, 9.5, th().accent);
                            check_mark(&p, cc, 4.5, Stroke::new(1.8, th().on_accent));
                        } else {
                            let ch = hover.map(|h| h.distance(cc) < 11.0).unwrap_or(false);
                            p.circle_stroke(cc, 9.0, Stroke::new(1.2, th().ink));
                            if ch {
                                check_mark(&p, cc, 4.0, Stroke::new(1.3, th().ink2));
                            }
                        }
                    }
                    GCol::Name => {
                        let indent = (t.level as f32 - 1.0) * 22.0;
                        let x0 = cell.left() + 8.0 + indent;
                        let is_parent = i + 1 < n && self.proj.tasks[i + 1].level > t.level;
                        if is_parent {
                            if t.collapsed {
                                chevron_right(&p, pos2(x0 + 6.0, cy), 5.0, th().ink);
                            } else {
                                chevron_down(&p, pos2(x0 + 6.0, cy), 5.5, th().ink);
                            }
                        }
                        let tx = x0 + 22.0;
                        let selected_one = selected && self.sel.len() == 1 && !edit_here;
                        let reserve = if selected_one { 64.0 } else { 12.0 };
                        let col = if done && !t.summary { th().ink2 } else { th().ink };
                        if edit_col != Some(Col::Name) {
                            let g = trunc(&p, &t.name, font(15.0), col, cell.right() - tx - reserve);
                            let gw = g.size().x;
                            put(&p, pos2(tx, cy), g, col);
                            if done && !t.summary {
                                p.line_segment([pos2(tx, cy + 1.0), pos2(tx + gw, cy + 1.0)], Stroke::new(1.0, th().ink2));
                            }
                            if t.is_milestone() {
                                let dx = tx + gw + 10.0;
                                let r = 4.5;
                                p.add(Shape::convex_polygon(
                                    vec![pos2(dx, cy - r), pos2(dx + r, cy), pos2(dx, cy + r), pos2(dx - r, cy)],
                                    th().ink2,
                                    Stroke::NONE,
                                ));
                            }
                        }
                        if selected_one {
                            let br = Rect::from_min_max(pos2(cell.left() + 2.0, y + 1.0), pos2(cell.right() - 2.0, y + G_ROW_H - 1.0));
                            p.rect_stroke(br, 0.0, Stroke::new(1.5, th().accent), StrokeKind::Inside);
                            let ic = pos2(cell.right() - 46.0, cy);
                            p.circle_stroke(ic, 8.0, Stroke::new(1.2, th().accent));
                            p.text(ic + vec2(0.0, 0.5), Align2::CENTER_CENTER, "i", sb(11.0), th().accent);
                            let dc = pos2(cell.right() - 18.0, cy);
                            for d in [-5.0, 0.0, 5.0] {
                                p.circle_filled(dc + vec2(0.0, d), 1.4, th().ink);
                            }
                        } else if !t.notes.trim().is_empty() {
                            crate::icons::draw(&p, crate::icons::Icon::Note, pos2(cell.right() - 14.0, cy), 13.0, th().ink3);
                        }
                    }
                    GCol::Assigned => {
                        let names: Vec<String> = t.resource_uids().filter_map(|u| self.proj.resources.iter().find(|r| r.uid == u)).map(|r| r.name.clone()).collect();
                        let mut ax = cell.left() + 8.0 + 13.0;
                        if names.len() == 1 {
                            avatar(&p, pos2(ax, cy), 13.0, &names[0]);
                            let g = trunc(&p, &names[0], rg(15.0), th().ink, cw - 52.0);
                            put(&p, pos2(ax + 21.0, cy), g, th().ink);
                        } else {
                            let fit = (((cw - 16.0) / 32.0).floor() as usize).max(1);
                            let shown = if names.len() > fit { fit - 1 } else { names.len() };
                            for nm in names.iter().take(shown) {
                                avatar(&p, pos2(ax, cy), 13.0, nm);
                                ax += 32.0;
                            }
                            if names.len() > shown {
                                p.circle_filled(pos2(ax, cy), 13.0, th().chip);
                                p.text(pos2(ax, cy), Align2::CENTER_CENTER, format!("+{}", names.len() - shown), sb(11.0), th().ink);
                            }
                        }
                    }
                    GCol::Depends => {
                        let mut dx = cell.left() + 8.0;
                        let ids: Vec<usize> = t.preds.iter().filter_map(|l| self.proj.index_of_uid(l.pred)).map(|r| r + 1).collect();
                        for (m, id) in ids.iter().enumerate() {
                            let label = if simple && ids.len() == 1 { crate::easy::short_name(&self.proj.tasks[id - 1].name) } else { id.to_string() };
                            let g = p.layout_no_wrap(label, rg(14.0), th().ink);
                            let w = (g.size().x + 16.0).max(28.0);
                            if dx + w > cell.right() - 6.0 {
                                let more = ids.len() - m;
                                p.text(pos2(dx + 2.0, cy), Align2::LEFT_CENTER, format!("+{more}"), rg(13.0), th().ink2);
                                break;
                            }
                            let chip = Rect::from_min_size(pos2(dx, cy - 14.0), vec2(w, 28.0));
                            p.rect_filled(chip, 2.0, th().chip);
                            p.galley(pos2(chip.center().x - g.size().x / 2.0, cy - g.size().y / 2.0), g, th().ink);
                            dx += w + 6.0;
                        }
                    }
                    GCol::Duration => right_text(&self.proj.fmt_dur(t.duration), font(15.0)),
                    GCol::Effort => right_text(&hours(roll[i].1), font(15.0)),
                    GCol::Remaining => {
                        let rem = roll[i].1 * (100.0 - t.percent as f64) / 100.0;
                        right_text(&hours(rem), font(15.0));
                    }
                    GCol::Start => {
                        let label = if simple { crate::easy::friendly_date(t.start.date(), today) } else { us_date(t.start) };
                        p.text(pos2(cell.left() + 8.0, cy), Align2::LEFT_CENTER, label, font(15.0), th().ink);
                    }
                    GCol::Finish => {
                        let label = if simple { crate::easy::friendly_date(t.finish.date(), today) } else { us_date(t.finish) };
                        match due_state(t.finish, t.percent, today) {
                            Some((fill, is_today)) => {
                                let text = if is_today { "Today".to_string() } else { label };
                                let g = p.layout_no_wrap(text, font(15.0), th().ink);
                                let pr = Rect::from_min_size(pos2(cell.left() + 2.0, cy - 14.0), vec2(g.size().x + 20.0, 28.0));
                                p.rect_filled(pr, 14.0, fill);
                                p.galley(pos2(pr.left() + 10.0, cy - g.size().y / 2.0), g, th().ink);
                            }
                            None => {
                                p.text(pos2(cell.left() + 8.0, cy), Align2::LEFT_CENTER, label, font(15.0), th().ink);
                            }
                        }
                    }
                    GCol::Pct => right_text(&format!("{}%", t.percent), font(15.0)),
                    GCol::Custom(kk) => {
                        let v = self.proj.custom_value(i, kk as usize).to_string();
                        right_text(&v, font(15.0));
                    }
                }
            }
        }
        // An empty list is either a new plan or a view with nothing in it; say which.
        if rows.is_empty() {
            let (msg, hint) = if self.proj.tasks.is_empty() {
                ("No tasks yet.", "Click the row below to add the first one.")
            } else if self.grid_filter_active() || !self.filter.trim().is_empty() {
                ("No tasks match this view.", "Change or clear the filters to see the others.")
            } else {
                ("Nothing to show.", "Completed tasks are hidden.")
            };
            let cy = body.center().y - 10.0;
            bp.text(pos2(body.center().x, cy), Align2::CENTER_CENTER, msg, rg(15.5), th().ink);
            bp.text(pos2(body.center().x, cy + 22.0), Align2::CENTER_CENTER, hint, rg(12.5), th().ink2);
        }

        // a thin divider where the side-scrolling columns start
        if max_sx > 0.0 && self.grid_scroll_x > 0.0 {
            painter.line_segment([pos2(frozen_right, area.top()), pos2(frozen_right, area.bottom())], Stroke::new(1.0, th().line));
        }

        // ---- interaction ----
        let resp = ui.interact(body, ui.id().with("grid_body"), Sense::click_and_drag());
        let scroll_y = self.grid_scroll_y;
        let locate = |pos: Pos2| -> (usize, Option<(GCol, f32, f32)>) {
            let k = ((pos.y - body.top() + scroll_y) / G_ROW_H).floor().max(0.0) as usize;
            let hit = col_x.iter().copied().find(|(c, cx, cw)| pos.x >= *cx && pos.x < cx + cw && clip_for(*c).contains(pos));
            (k, hit)
        };
        let mods = ui.input(|i| i.modifiers);
        // hovering a date says how far away it is and why it's there
        if self.edit.is_none() && self.col_drag.is_none() && self.board_drag.is_none() && self.menu.is_none() {
            if let Some(hp) = resp.hover_pos() {
                let (k, hit) = locate(hp);
                if let (Some(i), Some((c @ (GCol::Start | GCol::Finish), _, _))) = (row_task(k), hit) {
                    let t = &self.proj.tasks[i];
                    let d = if c == GCol::Start { t.start.date() } else { t.finish.date() };
                    let head = format!("{} – {}", crate::easy::friendly_date(d, today), crate::easy::relative_days(d, today));
                    let why = self.why_dates(i);
                    resp.clone().on_hover_ui(|ui| {
                        ui.set_max_width(320.0);
                        ui.label(RichText::new(head).strong());
                        for line in &why {
                            ui.label(line);
                        }
                    });
                } else if let (Some(i), Some((GCol::Assigned, cx, cw))) = (row_task(k), hit) {
                    // stacked avatars only show initials, so hovering one names the person;
                    // the "+N" bubble lists everyone it stands for
                    let names: Vec<String> = self.proj.tasks[i]
                        .resource_uids()
                        .filter_map(|u| self.proj.resources.iter().find(|r| r.uid == u))
                        .map(|r| r.name.clone())
                        .collect();
                    if names.len() > 1 {
                        let cy = body.top() + k as f32 * G_ROW_H - scroll_y + G_ROW_H / 2.0;
                        let fit = (((cw - 16.0) / 32.0).floor() as usize).max(1);
                        let shown = if names.len() > fit { fit - 1 } else { names.len() };
                        let slot = ((hp.x - (cx + 8.0)) / 32.0).floor().max(0.0) as usize;
                        let centre = pos2(cx + 8.0 + 13.0 + slot as f32 * 32.0, cy);
                        if hp.distance(centre) <= 14.5 {
                            if slot < shown {
                                people_tip(ui.ctx(), centre, 13.0, &names[slot..slot + 1]);
                            } else if slot == shown && names.len() > shown {
                                people_tip(ui.ctx(), centre, 13.0, &names[shown..]);
                            }
                        }
                    }
                }
            }
        }
        if resp.clicked() || resp.secondary_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let (k, hit) = locate(pos);
                if let Some(GridRow::Group { key, .. }) = rows.get(k) {
                    if resp.clicked() {
                        let key = key.clone();
                        if !self.grid_groups_closed.remove(&key) {
                            self.grid_groups_closed.insert(key);
                        }
                        // a folded group's tasks can't stay selected out of sight
                        let shown = self.grid_task_rows();
                        self.sel.retain(|i| shown.contains(i));
                        if self.anchor.is_some_and(|a| !self.sel.contains(&a)) {
                            self.anchor = self.sel.first().copied();
                        }
                    }
                } else if let Some(i) = row_task(k) {
                    let t = &self.proj.tasks[i];
                    let is_parent = i + 1 < n && self.proj.tasks[i + 1].level > t.level;
                    let single_sel = self.sel.len() == 1 && self.sel[0] == i;
                    match hit {
                        Some((GCol::Check, _, _)) if resp.clicked() => {
                            self.sel = vec![i];
                            self.anchor = Some(i);
                            let target = if t.percent >= 100 { 0 } else { 100 };
                            self.actions.push(Action::Percent(target));
                        }
                        Some((GCol::Name, cx, cw)) if resp.clicked() && is_parent && {
                            let x0 = cx + 8.0 + (t.level as f32 - 1.0) * 22.0;
                            pos.x >= x0 - 4.0 && pos.x <= x0 + 18.0
                        } => {
                            let _ = cw;
                            self.proj.tasks[i].collapsed = !self.proj.tasks[i].collapsed;
                        }
                        Some((GCol::Name, cx, cw)) if resp.clicked() && single_sel && pos.x >= cx + cw - 56.0 => {
                            if pos.x >= cx + cw - 30.0 {
                                self.toggle_menu(Menu::Row(i), pos2(cx + cw - 30.0, body.top() + (k as f32 + 1.0) * G_ROW_H - scroll_y));
                            } else {
                                self.actions.push(Action::TaskInfo);
                            }
                        }
                        _ if resp.secondary_clicked() => {
                            if !self.sel.contains(&i) {
                                self.sel = vec![i];
                                self.anchor = Some(i);
                            }
                            self.menu = Some((Menu::Row(i), pos));
                        }
                        _ => {
                            if mods.shift {
                                let a = match self.anchor {
                                    Some(a) => task_pos(a).unwrap_or(k),
                                    None => k,
                                };
                                let (lo, hi) = (a.min(k), a.max(k));
                                self.sel = rows[lo..=hi]
                                    .iter()
                                    .filter_map(|r| match r {
                                        GridRow::Task(i) => Some(*i),
                                        GridRow::Group { .. } => None,
                                    })
                                    .collect();
                                self.anchor = Some(i);
                            } else if mods.command {
                                if let Some(p) = self.sel.iter().position(|&s| s == i) {
                                    self.sel.remove(p);
                                } else {
                                    self.sel.push(i);
                                }
                                self.anchor = Some(i);
                            } else {
                                self.sel = vec![i];
                                self.anchor = Some(i);
                                if single_sel {
                                    if let Some(col) = hit.and_then(|h| h.0.edit_col()) {
                                        self.start_edit(i, col);
                                    }
                                }
                            }
                        }
                    }
                } else if k == rows.len() && resp.clicked() {
                    self.sel.clear();
                    self.start_edit(n, Col::Name);
                } else {
                    self.sel.clear();
                }
            }
        }
        if resp.double_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let (k, hit) = locate(pos);
                if let Some(i) = row_task(k) {
                    match hit.and_then(|h| h.0.edit_col()) {
                        Some(c) => self.start_edit(i, c),
                        None => {
                            self.sel = vec![i];
                            self.actions.push(Action::TaskInfo);
                        }
                    }
                }
            }
        }

        // ---- cell editor ----
        if let Some(e) = self.edit.clone() {
            if !e.resource {
                let k = if e.row >= n { Some(rows.len()) } else { task_pos(e.row) };
                let gc = cols.iter().copied().find(|c| c.edit_col() == Some(e.col));
                match (k, gc.and_then(|g| col_x.iter().find(|c| c.0 == g).copied())) {
                    (Some(k), Some((g, cx, cw))) => {
                        let y = body.top() + k as f32 * G_ROW_H - self.grid_scroll_y;
                        // the box sits where the cell's own text is drawn, so the value doesn't jump
                        let text_x = if g == GCol::Name {
                            let lvl = if e.row < n { self.proj.tasks[e.row].level } else { 1 };
                            cx + 8.0 + (lvl as f32 - 1.0) * 22.0 + 22.0
                        } else {
                            cx + 8.0
                        };
                        let pad_left = 5.0;
                        let left = if g.right() { cx + 2.0 } else { text_x - pad_left - 1.5 };
                        let box_r = Rect::from_min_max(pos2(left, y + 4.0), pos2(cx + cw - 2.5, y + G_ROW_H - 4.0));
                        let cell = box_r.intersect(clip_for(g));
                        let look = CellLook { font_size: 15.0, radius: 6.0, pad_left, pad_right: 12.0, right: g.right(), select_all: true };
                        if cell.width() > 20.0 {
                            self.run_cell_editor(ui, cell, e, look);
                        } else {
                            self.edit = None;
                        }
                    }
                    _ => self.edit = None,
                }
            }
        }

        // ---- scrollbars ----
        let vr = Rect::from_min_max(pos2(full.right() - sb_w, body.top()), pos2(full.right(), area.bottom()));
        self.grid_scroll_y = scrollbar(ui, vr, true, self.grid_scroll_y, content_h, body.height(), "grid_v");
        if max_sx > 0.0 {
            let hr = Rect::from_min_max(pos2(frozen_right, area.bottom()), pos2(area.right(), full.bottom()));
            self.grid_scroll_x = scrollbar(ui, hr, false, self.grid_scroll_x, rest, scroll_view, "grid_h");
        }
    }

    // -----------------------------------------------------------------------
    // Board
    // -----------------------------------------------------------------------

    pub fn board_view(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let p = ui.painter_at(full);
        p.rect_filled(full, 0.0, th().surface);
        let n = self.proj.tasks.len();
        let filtering = self.filtering();
        let phases = self.phase_colors();
        // leaf tasks grouped by progress
        let mut groups: [Vec<usize>; 3] = [vec![], vec![], vec![]];
        for (i, t) in self.proj.tasks.iter().enumerate() {
            if t.summary || (filtering && !self.task_matches(i)) || !self.board_person_matches(i) {
                continue;
            }
            let g = if t.percent >= 100 { 2 } else if t.percent > 0 { 1 } else { 0 };
            groups[g].push(i);
        }
        let titles = ["Not started", "In progress", "Completed"];
        let gap = 16.0;
        // on a phone a column is nearly as wide as the screen and the board scrolls sideways
        let col_w = if self.compact { (full.width() - 56.0).clamp(220.0, 320.0) } else { ((full.width() - 32.0 - 2.0 * gap) / 3.0).clamp(250.0, 440.0) };
        let content_w = 32.0 + 3.0 * col_w + 2.0 * gap;
        let left = full.left() + 16.0 - self.board_scroll_x;
        let top = full.top() + 14.0;
        let card_h = 112.0;
        let max_len = groups.iter().map(|g| g.len()).max().unwrap_or(0) as f32;
        let content_h = 52.0 + max_len * (card_h + 10.0) + 20.0;
        let view_h = full.height() - 8.0;
        let ctx = ui.ctx().clone();
        if let Some(hp) = ctx.pointer_hover_pos() {
            if full.contains(hp) && self.dialog.is_none() && self.menu.is_none() && self.palette.is_none() {
                let d = ctx.input(|i| i.smooth_scroll_delta);
                self.board_scroll -= d.y;
                self.board_scroll_x -= d.x;
            }
        }
        self.board_scroll = self.board_scroll.clamp(0.0, (content_h - view_h).max(0.0));
        self.board_scroll_x = self.board_scroll_x.clamp(0.0, (content_w - full.width()).max(0.0));
        let parents = self.parent_names();
        let pointer = ctx.pointer_interact_pos();
        let released = ctx.input(|i| i.pointer.any_released());
        let mut drop_target: Option<usize> = None;
        for (g, items) in groups.iter().enumerate() {
            let cx = left + g as f32 * (col_w + gap);
            let colr = Rect::from_min_max(pos2(cx, top), pos2(cx + col_w, full.bottom()));
            let lane = Rect::from_min_max(colr.min, pos2(colr.right(), full.bottom() + 20.0));
            let mut lane_fill = th().sunken;
            if let (Some(_), Some(pp)) = (self.board_drag, pointer) {
                if colr.contains(pp) {
                    drop_target = Some(g);
                    lane_fill = th().accent_soft;
                }
            }
            p.rect(lane, 12.0, lane_fill, Stroke::new(1.0, if lane_fill == th().accent_soft { th().accent } else { th().line }), StrokeKind::Inside);
            let dot = [th().ink3, th().phases[4], th().success][g];
            p.circle_filled(pos2(cx + 20.0, top + 22.0), 4.5, dot);
            p.text(pos2(cx + 32.0, top + 22.0), Align2::LEFT_CENTER, titles[g], sb(14.0), th().ink);
            let tw = p.layout_no_wrap(titles[g].to_string(), sb(14.0), th().ink).size().x;
            crate::modern::pill(&p, pos2(cx + 40.0 + tw, top + 22.0), &items.len().to_string(), md(11.5), th().chip, th().ink2);
            let cp = p.with_clip_rect(Rect::from_min_max(pos2(cx, top + 44.0), pos2(cx + col_w, full.bottom())));
            for (m, &i) in items.iter().enumerate() {
                let y = top + 50.0 + m as f32 * (card_h + 10.0) - self.board_scroll;
                if y > full.bottom() || y + card_h < top + 40.0 {
                    continue;
                }
                let card = Rect::from_min_size(pos2(cx + 10.0, y), vec2(col_w - 20.0, card_h));
                let t = &self.proj.tasks[i];
                let selected = self.sel.contains(&i);
                let dragging = self.board_drag == Some(i);
                let pc = phases[i];
                crate::modern::shadow(&cp, card, 10.0, if dragging { 18 } else { 6 }, if dragging { 6 } else { 1 });
                cp.rect_filled(card, 10.0, if dragging { th().raised } else { th().surface });
                cp.rect_stroke(card, 10.0, Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { th().accent } else { th().line }), StrokeKind::Inside);
                // progress circle + name
                let cc = pos2(card.left() + 22.0, card.top() + 24.0);
                if t.percent >= 100 {
                    cp.circle_filled(cc, 9.0, th().success);
                    check_mark(&cp, cc, 4.3, Stroke::new(1.7, th().on_accent));
                } else {
                    cp.circle_stroke(cc, 8.5, Stroke::new(1.5, th().line_strong));
                }
                let col = if t.percent >= 100 { th().ink2 } else { th().ink };
                let g = trunc(&cp, &t.name, md(14.5), col, card.width() - 54.0);
                let gw = put(&cp, pos2(card.left() + 40.0, cc.y), g, col);
                if t.percent >= 100 {
                    cp.line_segment([pos2(card.left() + 40.0, cc.y + 1.0), pos2(card.left() + 40.0 + gw, cc.y + 1.0)], Stroke::new(1.0, th().ink2));
                }
                if let Some(pn) = parents.get(i).and_then(|x| x.as_ref()) {
                    let g = cp.layout_no_wrap(pn.clone(), md(11.5), deepen(pc));
                    let tr = Rect::from_min_size(pos2(card.left() + 40.0, card.top() + 37.0), vec2((g.size().x + 22.0).min(card.width() - 60.0), 20.0));
                    cp.rect_filled(tr, 6.0, mix(th().surface, pc, if th().dark { 0.22 } else { 0.12 }));
                    cp.circle_filled(pos2(tr.left() + 9.0, tr.center().y), 3.0, pc);
                    cp.with_clip_rect(tr.intersect(cp.clip_rect())).galley(pos2(tr.left() + 16.0, tr.center().y - g.size().y / 2.0), g, deepen(pc));
                }
                // progress bar
                let bar = Rect::from_min_size(pos2(card.left() + 40.0, card.top() + 66.0), vec2(card.width() - 92.0, 5.0));
                cp.rect_filled(bar, 2.5, th().chip);
                if t.percent > 0 {
                    cp.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * t.percent as f32 / 100.0).max(5.0), 5.0)), 2.5, if t.percent >= 100 { th().success } else { pc });
                }
                cp.text(pos2(card.right() - 14.0, bar.center().y), Align2::RIGHT_CENTER, format!("{}%", t.percent), md(11.5), th().ink2);
                // due date and people
                let by = card.bottom() - 22.0;
                let label = us_date(t.finish);
                match due_state(t.finish, t.percent, self.today) {
                    Some((fill, is_today)) => {
                        let text = if is_today { "Today".to_string() } else { label };
                        let g = cp.layout_no_wrap(text, md(12.0), th().ink);
                        let pr = Rect::from_min_size(pos2(card.left() + 34.0, by - 11.0), vec2(g.size().x + 30.0, 22.0));
                        cp.rect_filled(pr, 11.0, fill);
                        crate::icons::draw(&cp, crate::icons::Icon::Clock, pos2(pr.left() + 13.0, by), 11.0, th().ink2);
                        cp.galley(pos2(pr.left() + 22.0, by - g.size().y / 2.0), g, th().ink);
                    }
                    None => {
                        crate::icons::draw(&cp, crate::icons::Icon::Clock, pos2(card.left() + 46.0, by), 11.0, th().ink3);
                        cp.text(pos2(card.left() + 56.0, by), Align2::LEFT_CENTER, label, rg(12.5), th().ink2);
                    }
                }
                let mut ax = card.right() - 22.0;
                for u in t.assignments.iter().rev().take(4).map(|a| a.res) {
                    if let Some(r) = self.proj.resources.iter().find(|r| r.uid == u) {
                        avatar(&cp, pos2(ax, by), 11.0, &r.name);
                        ax -= 18.0;
                    }
                }
                let resp = ui.interact(card.intersect(Rect::from_min_max(pos2(cx, top + 44.0), full.max)), Id::new(("card", i)), Sense::click_and_drag());
                if resp.clicked() {
                    if (pointer.map(|pp| pp.distance(cc) < 12.0)).unwrap_or(false) {
                        self.sel = vec![i];
                        self.actions.push(Action::Percent(if t.percent >= 100 { 0 } else { 100 }));
                    } else {
                        self.sel = vec![i];
                        self.anchor = Some(i);
                    }
                }
                if resp.double_clicked() {
                    self.sel = vec![i];
                    self.actions.push(Action::TaskInfo);
                }
                if resp.secondary_clicked() {
                    self.sel = vec![i];
                    if let Some(pp) = pointer {
                        self.menu = Some((Menu::Row(i), pp));
                    }
                }
                if resp.drag_started() {
                    self.board_drag = Some(i);
                    self.sel = vec![i];
                }
            }
        }
        if let Some(i) = self.board_drag {
            if let Some(pp) = pointer {
                if i < n {
                    let ghost = Rect::from_min_size(pp - vec2(40.0, 20.0), vec2(240.0, 40.0));
                    let lp = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("card_ghost")));
                    lp.rect_filled(ghost, 6.0, th().raised);
                    lp.rect_stroke(ghost, 4.0, Stroke::new(1.5, th().accent), StrokeKind::Inside);
                    let g = trunc(&lp, &self.proj.tasks[i].name, rg(14.0), th().ink, 220.0);
                    put(&lp, pos2(ghost.left() + 10.0, ghost.center().y), g, th().ink);
                }
            }
            if released {
                if let Some(g) = drop_target {
                    let cur = self.proj.tasks.get(i).map(|t| t.percent).unwrap_or(0);
                    let target = match g {
                        0 => 0,
                        1 => {
                            if cur > 0 && cur < 100 {
                                cur
                            } else {
                                50
                            }
                        }
                        _ => 100,
                    };
                    if target != cur {
                        self.sel = vec![i];
                        self.actions.push(Action::Percent(target));
                    }
                }
                self.board_drag = None;
            }
        }
        if groups.iter().all(|g| g.is_empty()) {
            let msg = match self.board_people() {
                _ if !self.proj.tasks.iter().any(|t| !t.summary) => "No tasks yet. Add tasks in the Grid view.".to_string(),
                BoardPeople::Person(u) if !filtering => {
                    let name = self.proj.resources.iter().find(|r| r.uid == u).map(|r| r.name.as_str()).unwrap_or("");
                    format!("No cards for {name}.")
                }
                BoardPeople::Nobody if !filtering => "Every task has someone assigned.".to_string(),
                _ => "No cards match the search.".to_string(),
            };
            p.text(full.center(), Align2::CENTER_CENTER, msg, rg(15.0), th().ink2);
        }
    }

    /// Name of each task's parent summary (for board cards).
    fn parent_names(&self) -> Vec<Option<String>> {
        let mut stack: Vec<(u32, String)> = vec![];
        let mut out = vec![];
        for t in &self.proj.tasks {
            while stack.last().map(|(l, _)| *l >= t.level).unwrap_or(false) {
                stack.pop();
            }
            out.push(stack.last().map(|(_, n)| n.clone()));
            stack.push((t.level, t.name.clone()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CustomField, Task};
    use chrono::Duration;

    fn sample() -> (Project, NaiveDate) {
        let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        (Project::sample(today), today)
    }

    #[test]
    fn filters_narrow_by_status_person_and_flags() {
        let (p, today) = sample();

        let mut f = GridFilter { status: Some(TaskProgress::Done), ..Default::default() };
        assert!(filter_matches(&p, &f, 1, today), "Define requirements is done");
        assert!(!filter_matches(&p, &f, 6, today), "Order furniture is in progress");

        f.status = Some(TaskProgress::InProgress);
        assert!(!filter_matches(&p, &f, 1, today));
        assert!(filter_matches(&p, &f, 6, today));

        let mut f = GridFilter { person: Some(PersonPick::Person("Sam Rivera".into())), ..Default::default() };
        assert!(filter_matches(&p, &f, 6, today), "Order furniture is Sam's");
        assert!(!filter_matches(&p, &f, 7, today), "Network design is Jordan's");

        f.person = Some(PersonPick::Nobody);
        assert!(!filter_matches(&p, &f, 6, today));
        assert!(filter_matches(&p, &f, 19, today), "Move complete has no one on it");

        let f = GridFilter { milestone: true, ..Default::default() };
        assert!(filter_matches(&p, &f, 3, today), "Sign lease is a milestone");
        assert!(!filter_matches(&p, &f, 2, today));

        let f = GridFilter { notes: true, ..Default::default() };
        assert!(filter_matches(&p, &f, 5, today), "Floor plan has a note");
        assert!(!filter_matches(&p, &f, 6, today));
    }

    #[test]
    fn asking_for_done_tasks_wins_over_hiding_them() {
        let (p, today) = sample();
        let f = GridFilter { status: Some(TaskProgress::Done), ..Default::default() };
        let rows = visible_task_rows(&p, "", &f, true, today);
        assert!(rows.iter().any(|&i| p.tasks[i].percent >= 100 && !p.tasks[i].summary));
    }

    #[test]
    fn overdue_means_unfinished_and_past() {
        let (mut p, today) = sample();
        p.tasks[6].percent = 20;
        p.tasks[6].finish = today.and_hms_opt(9, 0, 0).unwrap() - Duration::days(1);
        let f = GridFilter { due: Some(DueRange::Overdue), ..Default::default() };
        assert!(filter_matches(&p, &f, 6, today));
        p.tasks[6].percent = 100;
        assert!(!filter_matches(&p, &f, 6, today), "finished work is not overdue");
    }

    #[test]
    fn search_looks_in_custom_fields_too() {
        let (mut p, today) = sample();
        p.custom_fields.push(CustomField { name: "Cost code".into(), field: "Text1".into(), field_id: 0, numeric: false });
        p.tasks[2].custom = vec!["C-102".into()];
        let rows = visible_task_rows(&p, "c-102", &GridFilter::default(), false, today);
        assert!(rows.contains(&2));
        assert!(!rows.contains(&3));
    }

    #[test]
    fn structured_filters_match_work_tasks_not_summary_rows() {
        let (p, today) = sample();
        let f = GridFilter { person: Some(PersonPick::Nobody), ..Default::default() };
        let rows = visible_task_rows(&p, "", &f, false, today);
        assert!(!rows.contains(&0), "Planning's own resource list is empty, but its work is assigned");
        assert!(!rows.contains(&4), "every task in Preparation is assigned");
        assert!(!rows.contains(&10), "every task in Moving is assigned");
        assert!(rows.contains(&15), "Wrap-up is above the unassigned Move complete");
        assert!(rows.contains(&19), "Move complete is unassigned");
        assert!(!rows.contains(&2), "Select new location is assigned");
    }

    #[test]
    fn filtering_text_keeps_the_summary_above_a_match() {
        let (p, today) = sample();
        let rows = visible_task_rows(&p, "Order furniture", &GridFilter::default(), false, today);
        assert!(rows.contains(&6), "the match");
        assert!(rows.contains(&4), "its summary, Preparation");
        assert!(!rows.contains(&0), "unrelated Planning summary");
        assert!(!rows.contains(&7), "Network design doesn't match");
    }

    #[test]
    fn grouping_makes_headings_and_folds_them() {
        let (p, today) = sample();
        let closed = HashSet::new();
        let rows = build_grid_rows(&p, "", &GridFilter::default(), false, today, GridGroup::Person, &[], &closed);
        let leaves = p.tasks.iter().filter(|t| !t.summary).count();
        assert_eq!(rows.iter().filter(|r| matches!(r, GridRow::Task(_))).count(), leaves);
        assert!(rows.iter().any(|r| matches!(r, GridRow::Group { title, .. } if title == "Alex Morgan")));
        let first = rows.iter().find_map(|r| match r {
            GridRow::Group { key, .. } => Some(key.clone()),
            _ => None,
        }).expect("a person heading");
        let mut folded = HashSet::new();
        folded.insert(first.clone());
        let rows2 = build_grid_rows(&p, "", &GridFilter::default(), false, today, GridGroup::Person, &[], &folded);
        assert!(rows2.iter().filter(|r| matches!(r, GridRow::Task(_))).count() < leaves);
        assert!(rows2.iter().any(|r| matches!(r, GridRow::Group { key, .. } if key == &first)));
    }

    #[test]
    fn grouping_by_phase_and_status_covers_every_task() {
        let (p, today) = sample();
        let leaves = p.tasks.iter().filter(|t| !t.summary).count();
        let closed = HashSet::new();
        for group in [GridGroup::Phase, GridGroup::Status] {
            let rows = build_grid_rows(&p, "", &GridFilter::default(), false, today, group, &[], &closed);
            assert_eq!(rows.iter().filter(|r| matches!(r, GridRow::Task(_))).count(), leaves);
            assert!(rows.iter().any(|r| matches!(r, GridRow::Group { .. })));
        }
        let phases = build_grid_rows(&p, "", &GridFilter::default(), false, today, GridGroup::Phase, &[], &closed);
        for name in ["Planning", "Preparation", "Moving", "Wrap-up"] {
            assert!(phases.iter().any(|r| matches!(r, GridRow::Group { title, .. } if title == name)), "{name}");
        }
        let statuses = build_grid_rows(&p, "", &GridFilter::default(), false, today, GridGroup::Status, &[], &closed);
        let titles: Vec<&str> = statuses
            .iter()
            .filter_map(|r| match r {
                GridRow::Group { title, .. } => Some(title.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(titles, ["Not started", "In progress", "Completed"]);
    }

    #[test]
    fn a_flat_plan_gets_one_phase_group() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let mut p = Project::new_blank(today);
        for name in ["Write it", "Check it"] {
            let uid = p.alloc_uid();
            let mut t = Task::new(uid, name, 480);
            t.level = 1;
            p.tasks.push(t);
        }
        p.schedule();
        let rows = build_grid_rows(&p, "", &GridFilter::default(), false, today, GridGroup::Phase, &[], &HashSet::new());
        let groups: Vec<&str> = rows
            .iter()
            .filter_map(|r| match r {
                GridRow::Group { title, .. } => Some(title.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(groups, ["All tasks"]);
        assert_eq!(rows.iter().filter(|r| matches!(r, GridRow::Task(_))).count(), 2);
    }

    #[test]
    fn sorting_follows_the_chosen_columns() {
        let (p, _) = sample();
        let mut tasks: Vec<usize> = (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).collect();
        sort_task_rows(&p, &[GridSort { col: "finish".into(), desc: false }], &mut tasks);
        for pair in tasks.windows(2) {
            assert!(p.tasks[pair[0]].finish <= p.tasks[pair[1]].finish);
        }
        sort_task_rows(&p, &[GridSort { col: "finish".into(), desc: true }], &mut tasks);
        for pair in tasks.windows(2) {
            assert!(p.tasks[pair[0]].finish >= p.tasks[pair[1]].finish);
        }
        // the second column breaks ties in the first
        sort_task_rows(
            &p,
            &[GridSort { col: "pct".into(), desc: true }, GridSort { col: "name".into(), desc: false }],
            &mut tasks,
        );
        for pair in tasks.windows(2) {
            let (a, b) = (&p.tasks[pair[0]], &p.tasks[pair[1]]);
            assert!(a.percent > b.percent || (a.percent == b.percent && a.name.to_lowercase() <= b.name.to_lowercase()));
        }
    }

    #[test]
    fn grid_settings_and_views_round_trip_through_settings() {
        let filter = GridFilter {
            due: Some(DueRange::Week),
            person: Some(PersonPick::Person("Sam Rivera".into())),
            ..Default::default()
        };
        let mut prefs = Prefs::default();
        prefs.grid_sort.push(GridSort { col: "finish".into(), desc: true });
        prefs.grid_group = GridGroup::Person;
        prefs.grid_widths.insert("assigned".into(), 240.0);
        prefs.saved_views.push(SavedView {
            name: "This week".into(),
            filter: "lease".into(),
            grid_filter: filter.clone(),
            sort: prefs.grid_sort.clone(),
            group: GridGroup::Phase,
        });
        let json = serde_json::to_string(&prefs).unwrap();
        let back: Prefs = serde_json::from_str(&json).unwrap();
        assert_eq!(back.grid_sort.len(), 1);
        assert!(back.grid_sort[0].desc);
        assert_eq!(back.grid_group, GridGroup::Person);
        assert_eq!(back.grid_widths.get("assigned"), Some(&240.0));
        assert_eq!(back.saved_views.len(), 1);
        assert_eq!(back.saved_views[0].grid_filter, filter);
        assert_eq!(back.saved_views[0].group, GridGroup::Phase);
        // older settings without any Grid view fields still load
        let old: Prefs = serde_json::from_str("{}").unwrap();
        assert!(old.grid_sort.is_empty());
        assert_eq!(old.grid_group, GridGroup::None);
        assert!(old.grid_widths.is_empty());
        assert!(old.saved_views.is_empty());
    }
}
