//! Who is busy when: planned hours per person, week by week.
//!
//! Each assignment's work is spread over the working days the task runs (counted on the task
//! and resource calendars), then added up for each week and compared with the hours the
//! person is available in that week. Weeks over 100 % are the ones where a person is booked
//! for more time than they have, which is what makes a plan slip in real life.

use crate::app::*;
use crate::gantt::{draw_view_strip, scrollbar};
use crate::icons::{draw as icon, Icon};
use crate::model::*;
use crate::modern::{avatar, md, rg, sb, trunc};
use chrono::{Datelike, Duration, NaiveDate};
use egui::*;
use std::collections::HashMap;

/// One person's planned hours and available time, week by week.
pub struct PersonLoad {
    pub uid: u32,
    pub name: String,
    /// Planned hours in each week (same length as `Workload::weeks`).
    pub hours: Vec<f64>,
    /// Hours the person is available in each week (their calendar and max units).
    pub capacity: Vec<f64>,
    /// Names of the tasks booked in each week, for the tooltip.
    pub tasks: Vec<Vec<String>>,
    pub total: f64,
    pub capacity_total: f64,
}

impl PersonLoad {
    /// Planned hours as a share of the available hours (0 when both are 0).
    pub fn util(&self, w: usize) -> f64 {
        let hours = self.hours.get(w).copied().unwrap_or(0.0);
        let capacity = self.capacity.get(w).copied().unwrap_or(0.0);
        if capacity > 0.0 {
            hours / capacity
        } else if hours > 0.0 {
            f64::INFINITY
        } else {
            0.0
        }
    }

    pub fn overbooked(&self, w: usize) -> bool {
        let hours = self.hours.get(w).copied().unwrap_or(0.0);
        let capacity = self.capacity.get(w).copied().unwrap_or(0.0);
        hours > capacity + 1e-6
    }

    pub fn has_overbooked(&self) -> bool {
        (0..self.hours.len()).any(|w| self.overbooked(w))
    }
}

pub struct Workload {
    /// The Sunday starting each week, in order.
    pub weeks: Vec<NaiveDate>,
    pub people: Vec<PersonLoad>,
}

impl Workload {
    pub fn is_empty(&self) -> bool {
        self.weeks.is_empty() || self.people.is_empty()
    }

    pub fn overbooked_weeks(&self) -> usize {
        (0..self.weeks.len()).filter(|&w| self.people.iter().any(|p| p.overbooked(w))).count()
    }
}

/// What `compute` reads from the plan, hashed: while it stays the same, so does the workload.
pub(crate) fn inputs_key(p: &Project) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (p.start, p.calendar_uid, &p.calendars).hash(&mut h);
    for r in &p.resources {
        (r.uid, &r.name, r.kind, r.max_units.to_bits(), r.calendar).hash(&mut h);
    }
    for t in &p.tasks {
        (t.summary, t.start, t.finish, t.calendar, t.ignore_resource_calendar, &t.name).hash(&mut h);
        for a in &t.assignments {
            (a.res, a.work).hash(&mut h);
        }
        // where one task's assignments end and the next task's begin
        t.assignments.len().hash(&mut h);
    }
    h.finish()
}

/// `compute`, worked out again only when the plan has changed since the last frame.
fn cached(ctx: &Context, p: &Project) -> std::sync::Arc<Workload> {
    let id = Id::new("workload_cache");
    let key = inputs_key(p);
    if let Some((k, wl)) = ctx.data_mut(|d| d.get_temp::<(u64, std::sync::Arc<Workload>)>(id)) {
        if k == key {
            return wl;
        }
    }
    let wl = std::sync::Arc::new(compute(p));
    ctx.data_mut(|d| d.insert_temp(id, (key, wl.clone())));
    wl
}

/// Planned hours per person per week for the whole plan.
pub fn compute(p: &Project) -> Workload {
    let work_res: Vec<&Resource> = p.resources.iter().filter(|r| r.kind == ResKind::Work).collect();
    let has_tasks = p.tasks.iter().any(|t| !t.summary);
    if work_res.is_empty() || !has_tasks {
        return Workload { weeks: vec![], people: vec![] };
    }

    let mut start = p.start_moment().date();
    let mut finish = p.finish_date().date();
    for t in p.tasks.iter().filter(|t| !t.summary) {
        start = start.min(t.start.date());
        finish = finish.max(t.finish.date());
    }
    let first = week_start(start);
    let last = week_start(finish);
    let count = (((last - first).num_days() / 7) + 1).max(1) as usize;
    let weeks: Vec<NaiveDate> = (0..count).map(|i| first + Duration::days(7 * i as i64)).collect();
    let week_of = |d: NaiveDate| -> usize {
        (((week_start(d) - first).num_days() / 7).clamp(0, count as i64 - 1)) as usize
    };

    let mut hours: HashMap<u32, Vec<f64>> = work_res.iter().map(|r| (r.uid, vec![0.0; count])).collect();
    let mut names: HashMap<u32, Vec<Vec<String>>> = work_res.iter().map(|r| (r.uid, vec![Vec::new(); count])).collect();

    // Work happens on the days that are working days for both the task and the person (only the
    // task's when it ignores resource calendars), the calendars the scheduler uses. Most tasks
    // share a few calendars, so each pair is worked out once.
    let mut cals: HashMap<(Option<u32>, Option<u32>), Cal> = HashMap::new();
    let res_by_uid: HashMap<u32, &Resource> = p.resources.iter().rev().map(|r| (r.uid, r)).collect();
    let mut days: Vec<NaiveDate> = Vec::new();
    for t in p.tasks.iter().filter(|t| !t.summary && !t.assignments.is_empty()) {
        let task_cal = t.calendar.filter(|u| p.calendar_by_uid(*u).is_some());
        for a in &t.assignments {
            if a.work <= 0 {
                continue;
            }
            let Some(&res) = res_by_uid.get(&a.res) else { continue };
            if res.kind != ResKind::Work {
                continue;
            }
            let res_cal = match task_cal {
                Some(_) if t.ignore_resource_calendar => None,
                _ => Some(res.calendar.filter(|u| p.calendar_by_uid(*u).is_some()).unwrap_or(p.calendar_uid)),
            };
            let cal = cals.entry((task_cal, res_cal)).or_insert_with(|| match (task_cal, res_cal) {
                (Some(tc), Some(rc)) => p.cal(tc).intersect(&p.cal(rc)),
                (Some(tc), None) => p.cal(tc),
                (None, Some(rc)) => p.cal(rc),
                (None, None) => p.calendar(),
            });
            days.clear();
            let mut d = t.start.date();
            // a task that finishes at midnight is done by the end of the day before
            let end = if t.finish > t.start && t.finish.time() == chrono::NaiveTime::MIN {
                t.finish.date() - Duration::days(1)
            } else {
                t.finish.date()
            };
            while d <= end {
                if cal.is_work_day(d) {
                    days.push(d);
                }
                d += Duration::days(1);
            }
            // A manual task placed entirely on days off still has work: keep it on its start.
            if days.is_empty() {
                days.push(t.start.date());
            }
            let per_day = a.work as f64 / days.len() as f64 / 60.0;
            let mut last_week = None;
            for &d in &days {
                let w = week_of(d);
                if let Some(v) = hours.get_mut(&a.res) {
                    v[w] += per_day;
                }
                // the days come in order, so each week's name is checked once
                if last_week == Some(w) {
                    continue;
                }
                last_week = Some(w);
                if let Some(ns) = names.get_mut(&a.res) {
                    if !ns[w].iter().any(|n| n == &t.name) {
                        ns[w].push(t.name.clone());
                    }
                }
            }
        }
    }

    let mut people = Vec::with_capacity(work_res.len());
    for res in work_res {
        let cal = p.cal(res.calendar.unwrap_or(p.calendar_uid));
        let capacity: Vec<f64> = weeks
            .iter()
            .map(|monday| {
                (0..7)
                    .map(|k| cal.day_minutes(*monday + Duration::days(k)) as f64 / 60.0 * res.max_units)
                    .sum()
            })
            .collect();
        let hours = hours.remove(&res.uid).unwrap_or_else(|| vec![0.0; count]);
        let tasks = names.remove(&res.uid).unwrap_or_else(|| vec![Vec::new(); count]);
        people.push(PersonLoad {
            uid: res.uid,
            name: res.name.clone(),
            total: hours.iter().sum(),
            capacity_total: capacity.iter().sum(),
            hours,
            capacity,
            tasks,
        });
    }
    Workload { weeks, people }
}

fn hour_text(h: f64) -> String {
    if h < 0.05 {
        String::new()
    } else if (h - h.round()).abs() < 0.05 {
        format!("{}h", h.round() as i64)
    } else {
        format!("{:.1}h", h)
    }
}

fn cell_fill(util: f64) -> Color32 {
    let t = th();
    if util <= 0.0 {
        t.surface
    } else if util > 1.0 + 1e-6 {
        t.danger_soft
    } else if util >= 0.995 {
        t.warn_soft
    } else if util >= 0.6 {
        mix(t.surface, t.success, 0.20)
    } else {
        mix(t.surface, t.success, 0.10)
    }
}

impl PlanApp {
    pub fn workload_view(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let strip = Rect::from_min_max(full.min, pos2(full.left() + 6.0, full.bottom()));
        draw_view_strip(ui, strip, View::Workload.label());
        let area = Rect::from_min_max(pos2(strip.right() + 8.0, full.top() + 6.0), full.max - vec2(8.0, 6.0));
        let wl = cached(ui.ctx(), &self.proj);
        let p = ui.painter_at(area);

        if wl.is_empty() {
            let no_people = !self.proj.resources.iter().any(|r| r.kind == ResKind::Work);
            let (title, text) = if no_people {
                ("No people yet", "Add people in the People view, then assign them to tasks to see how busy they are.")
            } else {
                ("No work planned yet", "Assign people to tasks and their weeks will fill up here.")
            };
            icon(&p, Icon::Chart, pos2(area.center().x, area.center().y - 34.0), 34.0, th().ink3);
            p.text(pos2(area.center().x, area.center().y + 8.0), Align2::CENTER_CENTER, title, sb(17.0), th().ink);
            p.text(pos2(area.center().x, area.center().y + 32.0), Align2::CENTER_CENTER, text, md(13.0), th().ink2);
            return;
        }

        let name_w = (area.width() * 0.26).clamp(150.0, 230.0);
        let head_h = 56.0;
        let row_h = 44.0;
        let body = Rect::from_min_max(pos2(area.left() + name_w, area.top() + head_h), pos2(area.right() - 8.0, area.bottom() - 10.0));
        let header = Rect::from_min_max(pos2(body.left(), area.top()), pos2(body.right(), body.top()));
        let n = wl.weeks.len();
        let mut col_w = body.width() / n as f32;
        if col_w < 56.0 {
            col_w = 56.0;
        }
        col_w = col_w.min(150.0);
        let total_w = col_w * n as f32;
        let max_sx = (total_w - body.width()).max(0.0);
        self.work_scroll_x = self.work_scroll_x.clamp(0.0, max_sx);

        let content_h = wl.people.len() as f32 * row_h;
        self.work_scroll_y = self.work_scroll_y.clamp(0.0, (content_h - body.height()).max(0.0));

        // Wheel scrolls the weeks and people; Shift turns a vertical wheel sideways.
        if let Some(hover) = ui.ctx().pointer_hover_pos() {
            if area.contains(hover) && self.palette.is_none() && self.dialog.is_none() {
                let (delta, shift) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
                if shift {
                    self.work_scroll_x -= delta.y + delta.x;
                } else {
                    self.work_scroll_y -= delta.y;
                    self.work_scroll_x -= delta.x;
                }
            }
        }
        self.work_scroll_x = self.work_scroll_x.clamp(0.0, max_sx);
        self.work_scroll_y = self.work_scroll_y.clamp(0.0, (content_h - body.height()).max(0.0));
        let sx = self.work_scroll_x;
        let sy = self.work_scroll_y;
        let x_of = |w: usize| body.left() + w as f32 * col_w - sx;
        if let Some(w) = wl.weeks.iter().position(|week| *week <= self.today && self.today < *week + Duration::days(7)) {
            self.work_today_scroll = (w as f32 * col_w - col_w * 2.0).max(0.0);
        }

        // Headers: a corner cell, months, and the week each column starts on.
        p.rect_filled(Rect::from_min_max(area.min, pos2(body.left(), body.top())), 0.0, th().sunken);
        p.rect_filled(header, 0.0, th().sunken);
        p.line_segment([pos2(area.left(), body.top()), pos2(body.right(), body.top())], Stroke::new(1.0, th().line));
        p.line_segment([pos2(body.left(), area.top()), pos2(body.left(), body.bottom())], Stroke::new(1.0, th().line));
        let over_weeks = wl.overbooked_weeks();
        let subtitle = if over_weeks > 0 {
            format!("{over_weeks} week{} overbooked", if over_weeks == 1 { "" } else { "s" })
        } else {
            "Planned of available".to_string()
        };
        p.text(pos2(area.left() + 16.0, area.top() + 23.0), Align2::LEFT_CENTER, "Person", sb(12.5), th().ink);
        p.text(pos2(area.left() + 16.0, area.top() + 41.0), Align2::LEFT_CENTER, subtitle, md(11.0), if over_weeks > 0 { th().danger } else { th().ink3 });

        let hp = ui.painter_at(header);
        for w in 0..n {
            let x = x_of(w);
            if x + col_w < header.left() || x > header.right() {
                continue;
            }
            let week = wl.weeks[w];
            let is_month_start = w == 0 || week.month() != wl.weeks[w - 1].month();
            if is_month_start {
                let end = (w + 1..n).find(|&k| wl.weeks[k].month() != week.month()).unwrap_or(n);
                let span = Rect::from_min_max(pos2(x, header.top()), pos2(x_of(end).min(header.right()), header.top() + 24.0)).intersect(header);
                if span.width() > 2.0 {
                    let lp = ui.painter_at(span);
                    let lx = (x + 8.0).max(span.left() + 8.0);
                    lp.text(pos2(lx, span.center().y), Align2::LEFT_CENTER, week.format("%B %Y").to_string(), md(11.5), th().ink2);
                }
                if w > 0 {
                    hp.line_segment([pos2(x, header.top() + 4.0), pos2(x, header.bottom() - 4.0)], Stroke::new(1.0, th().line));
                }
            }
            let this_week = week <= self.today && self.today < week + Duration::days(7);
            if this_week {
                hp.rect_filled(Rect::from_min_size(pos2(x, header.top() + 24.0), vec2(col_w, header.height() - 24.0)), 0.0, th().accent_soft);
                hp.rect_filled(Rect::from_min_size(pos2(x, header.bottom() - 2.0), vec2(col_w, 2.0)), 0.0, th().accent);
            }
            let label = week.format("%-d %b").to_string();
            let (font, col) = if this_week { (sb(11.5), th().accent_ink) } else { (rg(11.5), th().ink2) };
            let g = hp.layout_no_wrap(label, font, col);
            hp.galley(pos2(x + 8.0, header.top() + 40.0 - g.size().y / 2.0), g, col);
        }

        let bp = ui.painter_at(body);
        // Row hover highlight and separators.
        let pointer = ui.ctx().pointer_hover_pos();
        for (i, _person) in wl.people.iter().enumerate() {
            let y = body.top() + i as f32 * row_h - sy;
            if y + row_h < body.top() || y > body.bottom() {
                continue;
            }
            let row = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), row_h));
            if pointer.is_some_and(|pp| row.contains(pp)) {
                bp.rect_filled(Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), row_h)), 0.0, th().hover);
            }
            bp.line_segment([pos2(area.left(), y + row_h), pos2(body.right(), y + row_h)], Stroke::new(1.0, th().line));
        }

        // People and their weeks.
        for (i, person) in wl.people.iter().enumerate() {
            let y = body.top() + i as f32 * row_h - sy;
            if y + row_h < body.top() || y > body.bottom() {
                continue;
            }
            let name_rect = Rect::from_min_size(pos2(area.left(), y), vec2(name_w, row_h));
            let np = ui.painter_at(name_rect);
            avatar(&np, pos2(name_rect.left() + 20.0, name_rect.center().y), 10.0, &person.name);
            let name_col = if person.has_overbooked() { th().danger } else { th().ink };
            let g = trunc(&np, &person.name, if person.has_overbooked() { sb(13.0) } else { md(13.0) }, name_col, name_w - 100.0);
            crate::modern::put(&np, pos2(name_rect.left() + 38.0, name_rect.center().y - 8.0), g, name_col);
            let usage = if person.capacity_total > 0.0 {
                format!("{} of {} h", fmt_num(person.total), fmt_num(person.capacity_total))
            } else if person.total > 0.0 {
                format!("{} h planned", fmt_num(person.total))
            } else {
                "Free".to_string()
            };
            let u = if person.capacity_total > 0.0 { person.total / person.capacity_total } else { 0.0 };
            let pct = format!("{}%", (u * 100.0).round() as i64);
            np.text(pos2(name_rect.left() + 38.0, name_rect.center().y + 10.0), Align2::LEFT_CENTER, usage, rg(11.0), if person.has_overbooked() { th().danger } else { th().ink3 });
            if person.capacity_total > 0.0 {
                np.text(pos2(name_rect.right() - 12.0, name_rect.center().y), Align2::RIGHT_CENTER, pct, md(11.0), if u > 1.0 { th().danger } else { th().ink3 });
            }
            let name_resp = ui.interact(name_rect, Id::new(("wl_name", person.uid)), Sense::click());
            if name_resp.double_clicked() {
                self.res_sel = Some(self.proj.resources.iter().position(|r| r.uid == person.uid).unwrap_or(i));
                self.actions.push(Action::SetView(View::Resources));
            }
            let _ = name_resp.on_hover_text("Double-click to open this person in the People view");

            for w in 0..n {
                let x = x_of(w);
                if x + col_w < body.left() || x > body.right() {
                    continue;
                }
                let util = person.util(w);
                let hours = person.hours[w];
                let cell = Rect::from_min_size(pos2(x + 2.0, y + 5.0), vec2(col_w - 4.0, row_h - 10.0)).intersect(body);
                if cell.width() < 2.0 {
                    continue;
                }
                let fill = cell_fill(util);
                if fill != th().surface {
                    bp.rect_filled(cell, 6.0, fill);
                }
                let over = person.overbooked(w);
                let text = hour_text(hours);
                if !text.is_empty() {
                    let (font, col) = if over { (sb(12.0), th().danger) } else if util >= 0.995 { (sb(12.0), th().ink) } else { (md(12.0), th().ink2) };
                    bp.text(cell.center(), Align2::CENTER_CENTER, text, font, col);
                }
                if cell.contains(ui.ctx().pointer_hover_pos().unwrap_or(pos2(-1e6, -1e6))) {
                    let week = wl.weeks[w];
                    let head = format!("{}  ·  week of {}", person.name, week.format("%-d %b"));
                    let load = if person.capacity[w] > 0.0 {
                        format!("{} planned of {} available ({}%)", hour_text(hours), hour_text(person.capacity[w]), (util * 100.0).round() as i64)
                    } else if hours > 0.0 {
                        format!("{} planned; no working time available", hour_text(hours))
                    } else {
                        "No work planned".to_string()
                    };
                    let over_text = if over {
                        Some(format!("Overbooked by {}", hour_text(hours - person.capacity[w])))
                    } else {
                        None
                    };
                    let tasks = person.tasks[w].clone();
                    let resp = ui.interact(cell, Id::new(("wl_cell", person.uid, w)), Sense::hover());
                    resp.on_hover_ui(move |ui| {
                        ui.label(RichText::new(head).strong());
                        ui.label(load);
                        if let Some(t) = over_text {
                            ui.colored_label(th().danger, t);
                        }
                        if !tasks.is_empty() {
                            ui.separator();
                            for t in tasks.iter().take(7) {
                                ui.label(format!("• {t}"));
                            }
                            if tasks.len() > 7 {
                                ui.label(format!("+{} more", tasks.len() - 7));
                            }
                        }
                    });
                }
            }
        }

        // Scrollbars.
        self.work_scroll_x = scrollbar(ui, Rect::from_min_max(pos2(body.left(), area.bottom() - 8.0), pos2(body.right(), area.bottom())), false, self.work_scroll_x, total_w, body.width(), "wl_hbar");
        self.work_scroll_y = scrollbar(ui, Rect::from_min_max(pos2(area.right() - 7.0, body.top()), pos2(area.right(), body.bottom())), true, self.work_scroll_y, content_h, body.height(), "wl_vbar");
        if content_h + 34.0 < body.height() {
            p.text(
                pos2(area.left() + 16.0, body.top() + content_h + 24.0),
                Align2::LEFT_CENTER,
                "Planned hours are spread evenly over each task's working days.",
                rg(11.5),
                th().ink3,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_person(p: &mut Project, name: &str) -> u32 {
        let uid = p.alloc_res_uid();
        p.resources.push(Resource::new(uid, name));
        uid
    }

    fn add_task(p: &mut Project, name: &str, days: f64, res: u32, units: f64) -> usize {
        let uid = p.alloc_uid();
        let dur = (days * DAY_MIN as f64) as i64;
        let mut t = Task::new(uid, name, dur);
        t.assignments = vec![Assignment::new(res, units, (dur as f64 * units) as i64)];
        p.tasks.push(t);
        p.tasks.len() - 1
    }

    #[test]
    fn work_is_spread_over_the_weeks_it_runs() {
        // Monday 5 January 2026.
        let start = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let mut p = Project::new_blank(start);
        let alex = add_person(&mut p, "Alex");
        add_task(&mut p, "Design", 2.0, alex, 1.0);
        p.schedule();

        let wl = compute(&p);
        let load = wl.people.iter().find(|x| x.uid == alex).unwrap();
        assert_eq!(wl.weeks.len(), 1);
        assert!((load.hours[0] - 16.0).abs() < 1e-9, "16 hours of work, got {}", load.hours[0]);
        assert!((load.capacity[0] - 40.0).abs() < 1e-9, "a five-day week holds 40 hours");
        assert!(!load.overbooked(0));
    }

    #[test]
    fn the_kept_workload_follows_every_change_it_depends_on() {
        let start = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let mut p = Project::new_blank(start);
        let alex = add_person(&mut p, "Alex");
        add_task(&mut p, "Build", 5.0, alex, 1.0);
        p.schedule();
        let changes: Vec<fn(&mut Project)> = vec![
            |p| p.tasks[0].name = "Build it".into(),
            |p| {
                p.tasks[0].duration *= 2;
                p.schedule()
            },
            |p| p.tasks[0].assignments[0].work += 60,
            |p| p.tasks[0].assignments.clear(),
            |p| p.resources[0].max_units = 0.5,
            |p| p.resources[0].name = "Alexa".into(),
            |p| p.resources[0].kind = ResKind::Material,
            |p| p.calendars[0].exceptions.push(CalException { name: "Off".into(), from: p.start, to: p.start, periods: vec![] }),
            |p| p.calendars[0].week[3] = Some(vec![(480, 720)]),
            |p| p.start += Duration::days(7),
        ];
        for (k, change) in changes.into_iter().enumerate() {
            let mut q = p.clone();
            change(&mut q);
            assert_ne!(inputs_key(&p), inputs_key(&q), "change {k}");
        }
        // a change elsewhere keeps it
        let mut q = p.clone();
        q.tasks[0].notes = "Ask first".into();
        assert_eq!(inputs_key(&p), inputs_key(&q));
    }

    #[test]
    fn two_jobs_at_once_make_a_week_overbooked() {
        let start = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let mut p = Project::new_blank(start);
        let alex = add_person(&mut p, "Alex");
        add_task(&mut p, "Build", 5.0, alex, 1.0);
        add_task(&mut p, "Document", 5.0, alex, 1.0);
        p.schedule();

        let wl = compute(&p);
        let load = wl.people.iter().find(|x| x.uid == alex).unwrap();
        assert!(load.overbooked(0));
        assert!((load.hours[0] - 80.0).abs() < 1e-9);
        assert_eq!(wl.overbooked_weeks(), 1);
    }

    #[test]
    fn a_task_ignoring_resource_calendars_uses_its_own() {
        // Wednesday 7 January 2026
        let start = NaiveDate::from_ymd_opt(2026, 1, 7).unwrap();
        let mut p = Project::new_blank(start);
        let alex = add_person(&mut p, "Alex");
        // Alex is off the next Monday and Tuesday, but the task works to its own calendar
        let c = p.ensure_resource_calendar(alex).unwrap();
        let monday = NaiveDate::from_ymd_opt(2026, 1, 12).unwrap();
        let off = CalException { name: "Off".into(), from: monday, to: monday + Duration::days(1), periods: vec![] };
        p.calendars.iter_mut().find(|x| x.uid == c).unwrap().exceptions.push(off);
        let tc = p.alloc_cal_uid();
        p.calendars.push(WorkCalendar::derived(tc, "Task", p.calendar_uid));
        let i = add_task(&mut p, "Build", 5.0, alex, 1.0);
        p.tasks[i].calendar = Some(tc);
        p.tasks[i].ignore_resource_calendar = true;
        p.schedule();
        assert_eq!(p.tasks[i].finish.date(), monday + Duration::days(1));

        let wl = compute(&p);
        let load = wl.people.iter().find(|x| x.uid == alex).unwrap();
        assert!((load.hours[0] - 24.0).abs() < 1e-9 && (load.hours[1] - 16.0).abs() < 1e-9, "got {:?}", load.hours);
    }

    #[test]
    fn a_task_finishing_at_midnight_has_no_work_the_next_day() {
        let start = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let mut p = Project::new_blank(start);
        let alex = add_person(&mut p, "Alex");
        let tc = p.alloc_cal_uid();
        let mut day = WorkCalendar::derived(tc, "24 Hours", p.calendar_uid);
        day.week = std::array::from_fn(|_| Some(vec![(0, 1440)]));
        p.calendars.push(day);
        p.resources[0].calendar = Some(tc);
        // three days round the clock from Thursday, finishing at midnight as Sunday begins
        let i = add_task(&mut p, "Watch", 3.0 * 1440.0 / DAY_MIN as f64, alex, 1.0);
        p.tasks[i].calendar = Some(tc);
        p.tasks[i].mode = TaskMode::Manual;
        p.tasks[i].manual_start = NaiveDate::from_ymd_opt(2026, 1, 8).unwrap().and_hms_opt(0, 0, 0);
        p.schedule();
        assert_eq!(p.tasks[i].finish, NaiveDate::from_ymd_opt(2026, 1, 11).unwrap().and_hms_opt(0, 0, 0).unwrap());

        let wl = compute(&p);
        let load = wl.people.iter().find(|x| x.uid == alex).unwrap();
        assert_eq!(wl.weeks.len(), 2);
        assert!((load.hours[0] - 72.0).abs() < 1e-6 && load.hours[1] == 0.0, "got {:?}", load.hours);
    }
}
