//! Who is busy when: planned hours per person, week by week.

use crate::{app::*, gantt::scrollbar, icons::{draw as icon, Icon}, model::*, modern::{avatar, md, rg, sb, trunc}};
use chrono::{Datelike, Duration, NaiveDate};
use egui::*;
use std::collections::HashMap;

pub struct PersonLoad {
    pub uid: u32, pub name: String, pub hours: Vec<f64>, pub capacity: Vec<f64>,
    pub tasks: Vec<Vec<String>>, pub total: f64, pub capacity_total: f64,
}
impl PersonLoad {
    pub fn util(&self, w: usize) -> f64 {
        let (h, c) = (self.hours.get(w).copied().unwrap_or(0.0), self.capacity.get(w).copied().unwrap_or(0.0));
        if c > 0.0 { h / c } else if h > 0.0 { f64::INFINITY } else { 0.0 }
    }
    pub fn overbooked(&self, w: usize) -> bool { self.hours.get(w).copied().unwrap_or(0.0) > self.capacity.get(w).copied().unwrap_or(0.0) + 1e-6 }
    pub fn has_overbooked(&self) -> bool { (0..self.hours.len()).any(|w| self.overbooked(w)) }
}

pub struct Workload { pub weeks: Vec<NaiveDate>, pub people: Vec<PersonLoad> }
impl Workload {
    pub fn is_empty(&self) -> bool { self.weeks.is_empty() || self.people.is_empty() }
    pub fn overbooked_weeks(&self) -> usize { (0..self.weeks.len()).filter(|&w| self.people.iter().any(|p| p.overbooked(w))).count() }
}

pub(crate) fn inputs_key(p: &Project) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (p.start, p.calendar_uid, &p.calendars).hash(&mut h);
    for r in &p.resources { (r.uid, &r.name, r.kind, r.max_units.to_bits(), r.calendar).hash(&mut h); }
    for t in &p.tasks {
        (t.summary, t.start, t.finish, t.calendar, t.ignore_resource_calendar, &t.name, t.assignments.len()).hash(&mut h);
        for a in &t.assignments { (a.res, a.work).hash(&mut h); }
    }
    h.finish()
}

fn cached(ctx: &Context, p: &Project) -> std::sync::Arc<Workload> {
    let (id, key) = (Id::new("workload_cache"), inputs_key(p));
    if let Some((_, wl)) = ctx.data_mut(|d| d.get_temp::<(u64, std::sync::Arc<Workload>)>(id)).filter(|(k, _)| *k == key) { return wl; }
    let wl = std::sync::Arc::new(compute(p));
    ctx.data_mut(|d| d.insert_temp(id, (key, wl.clone())));
    wl
}

/// Planned hours per person per week for the whole plan.
pub fn compute(p: &Project) -> Workload {
    let work_res: Vec<&Resource> = p.resources.iter().filter(|r| r.kind == ResKind::Work).collect();
    if work_res.is_empty() || !p.tasks.iter().any(|t| !t.summary) { return Workload { weeks: vec![], people: vec![] }; }
    let (start, finish) = p.tasks.iter().filter(|t| !t.summary)
        .fold((p.start_moment().date(), p.finish_date().date()), |(s, f), t| (s.min(t.start.date()), f.max(t.finish.date())));
    let (first, last) = (week_start(start), week_start(finish));
    let count = (((last - first).num_days() / 7) + 1).max(1) as usize;
    let weeks: Vec<NaiveDate> = (0..count).map(|i| first + Duration::days(7 * i as i64)).collect();
    let week_of = |d: NaiveDate| (((week_start(d) - first).num_days() / 7).clamp(0, count as i64 - 1)) as usize;

    let res_idx: HashMap<u32, usize> = work_res.iter().enumerate().rev().map(|(i, r)| (r.uid, i)).collect();
    let (mut hours, mut names) = (vec![vec![0.0; count]; work_res.len()], vec![vec![Vec::new(); count]; work_res.len()]);
    let (mut cals, mut days): (HashMap<(Option<u32>, Option<u32>), Cal>, Vec<NaiveDate>) = (HashMap::new(), Vec::new());
    for t in p.tasks.iter().filter(|t| !t.summary && !t.assignments.is_empty()) {
        let task_cal = t.calendar.filter(|u| p.calendar_by_uid(*u).is_some());
        let end = if t.finish > t.start && t.finish.time() == chrono::NaiveTime::MIN { t.finish.date() - Duration::days(1) } else { t.finish.date() };
        for a in &t.assignments {
            if a.work <= 0 { continue; }
            let Some(&ri) = res_idx.get(&a.res) else { continue };
            let res_cal = if task_cal.is_some() && t.ignore_resource_calendar { None }
                else { Some(work_res[ri].calendar.filter(|u| p.calendar_by_uid(*u).is_some()).unwrap_or(p.calendar_uid)) };
            let cal = cals.entry((task_cal, res_cal)).or_insert_with(|| p.calendar_for(task_cal, res_cal));
            days.clear();
            days.extend((0..=(end - t.start.date()).num_days()).map(|k| t.start.date() + Duration::days(k)).filter(|&d| cal.is_work_day(d)));
            if days.is_empty() { days.push(t.start.date()); }
            let (per_day, mut last_w) = (a.work as f64 / days.len() as f64 / 60.0, None);
            for &d in &days {
                let w = week_of(d);
                hours[ri][w] += per_day;
                if last_w != Some(w) {
                    last_w = Some(w);
                    if !names[ri][w].iter().any(|n| n == &t.name) { names[ri][w].push(t.name.clone()); }
                }
            }
        }
    }
    let people = work_res.into_iter().zip(hours).zip(names).map(|((res, hours), tasks)| {
        let cal = p.cal(res.calendar.unwrap_or(p.calendar_uid));
        let capacity: Vec<f64> = weeks.iter().map(|s| (0..7).map(|k| cal.day_minutes(*s + Duration::days(k)) as f64 / 60.0 * res.max_units).sum()).collect();
        PersonLoad { uid: res.uid, name: res.name.clone(), total: hours.iter().sum(), capacity_total: capacity.iter().sum(), hours, capacity, tasks }
    }).collect();
    Workload { weeks, people }
}

fn hour_text(h: f64) -> String {
    if h < 0.05 { String::new() } else if (h - h.round()).abs() < 0.05 { format!("{}h", h.round() as i64) } else { format!("{h:.1}h") }
}
fn cell_fill(u: f64) -> Color32 {
    let t = th();
    if u <= 0.0 { t.surface } else if u > 1.0 + 1e-6 { t.danger_soft } else if u >= 0.995 { t.warn_soft } else { mix(t.surface, t.success, if u >= 0.6 { 0.20 } else { 0.10 }) }
}

impl PlanApp {
    pub fn workload_view(&mut self, ui: &mut Ui) {
        let (t, full) = (th(), ui.available_rect_before_wrap());
        ui.allocate_rect(full, Sense::hover());
        let area = Rect::from_min_max(full.min + vec2(14.0, 6.0), full.max - vec2(8.0, 6.0));
        let (wl, p) = (cached(ui.ctx(), &self.proj), ui.painter_at(area));
        if wl.is_empty() {
            let (title, text) = if !self.proj.resources.iter().any(|r| r.kind == ResKind::Work) {
                ("No people yet", "Add people in the People view, then assign them to tasks to see how busy they are.")
            } else { ("No work planned yet", "Assign people to tasks and their weeks will fill up here.") };
            let c = area.center();
            icon(&p, Icon::Chart, pos2(c.x, c.y - 34.0), 34.0, t.ink3);
            p.text(pos2(c.x, c.y + 8.0), Align2::CENTER_CENTER, title, sb(17.0), t.ink);
            p.text(pos2(c.x, c.y + 32.0), Align2::CENTER_CENTER, text, md(13.0), t.ink2);
            return;
        }
        let (name_w, head_h, row_h, n) = ((area.width() * 0.26).clamp(150.0, 230.0), 56.0, 44.0, wl.weeks.len());
        let body = Rect::from_min_max(pos2(area.left() + name_w, area.top() + head_h), pos2(area.right() - 8.0, area.bottom() - 10.0));
        let header = Rect::from_min_max(pos2(body.left(), area.top()), pos2(body.right(), body.top()));
        let col_w = (body.width() / n as f32).clamp(56.0, 150.0);
        let (total_w, content_h, pointer) = (col_w * n as f32, wl.people.len() as f32 * row_h, ui.ctx().pointer_hover_pos());
        if pointer.is_some_and(|h| area.contains(h)) && self.palette.is_none() && self.dialog.is_none() {
            let (d, shift) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
            if shift { self.work_scroll_x -= d.y + d.x; } else { self.work_scroll_y -= d.y; self.work_scroll_x -= d.x; }
        }
        self.work_scroll_x = self.work_scroll_x.clamp(0.0, (total_w - body.width()).max(0.0));
        self.work_scroll_y = self.work_scroll_y.clamp(0.0, (content_h - body.height()).max(0.0));
        let ((sx, sy), line) = ((self.work_scroll_x, self.work_scroll_y), Stroke::new(1.0, t.line));
        let x_of = |w: usize| body.left() + w as f32 * col_w - sx;
        if let Some(w) = wl.weeks.iter().position(|wk| *wk <= self.today && self.today < *wk + Duration::days(7)) { self.work_today_scroll = (w as f32 * col_w - col_w * 2.0).max(0.0); }

        p.rect_filled(Rect::from_min_max(area.min, pos2(body.right(), body.top())), 0.0, t.sunken);
        p.line_segment([pos2(area.left(), body.top()), pos2(body.right(), body.top())], line);
        p.line_segment([pos2(body.left(), area.top()), pos2(body.left(), body.bottom())], line);
        let ow = wl.overbooked_weeks();
        let sub = if ow > 0 { format!("{ow} week{} overbooked", if ow == 1 { "" } else { "s" }) } else { "Planned of available".into() };
        p.text(pos2(area.left() + 16.0, area.top() + 23.0), Align2::LEFT_CENTER, "Person", sb(12.5), t.ink);
        p.text(pos2(area.left() + 16.0, area.top() + 41.0), Align2::LEFT_CENTER, sub, md(11.0), if ow > 0 { t.danger } else { t.ink3 });

        let hp = ui.painter_at(header);
        for w in 0..n {
            let x = x_of(w);
            if x + col_w < header.left() || x > header.right() { continue; }
            let week = wl.weeks[w];
            if w == 0 || week.month() != wl.weeks[w - 1].month() {
                let end = (w + 1..n).find(|&k| wl.weeks[k].month() != week.month()).unwrap_or(n);
                let span = Rect::from_min_max(pos2(x, header.top()), pos2(x_of(end).min(header.right()), header.top() + 24.0)).intersect(header);
                if span.width() > 2.0 { ui.painter_at(span).text(pos2((x + 8.0).max(span.left() + 8.0), span.center().y), Align2::LEFT_CENTER, week.format("%B %Y").to_string(), md(11.5), t.ink2); }
                if w > 0 { hp.line_segment([pos2(x, header.top() + 4.0), pos2(x, header.bottom() - 4.0)], line); }
            }
            let this_week = week <= self.today && self.today < week + Duration::days(7);
            if this_week {
                hp.rect_filled(Rect::from_min_size(pos2(x, header.top() + 24.0), vec2(col_w, header.height() - 24.0)), 0.0, t.accent_soft);
                hp.rect_filled(Rect::from_min_size(pos2(x, header.bottom() - 2.0), vec2(col_w, 2.0)), 0.0, t.accent);
            }
            let (font, col) = if this_week { (sb(11.5), t.accent_ink) } else { (rg(11.5), t.ink2) };
            let g = hp.layout_no_wrap(week.format("%-d %b").to_string(), font, col);
            hp.galley(pos2(x + 8.0, header.top() + 40.0 - g.size().y / 2.0), g, col);
        }

        let bp = ui.painter_at(body);
        for (i, person) in wl.people.iter().enumerate() {
            let y = body.top() + i as f32 * row_h - sy;
            if y + row_h < body.top() || y > body.bottom() { continue; }
            let row = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), row_h));
            if pointer.is_some_and(|pp| row.contains(pp)) { bp.rect_filled(row, 0.0, t.hover); }
            bp.line_segment([pos2(area.left(), y + row_h), pos2(body.right(), y + row_h)], line);
            let name_rect = Rect::from_min_size(pos2(area.left(), y), vec2(name_w, row_h));
            let (np, over_any) = (ui.painter_at(name_rect), person.has_overbooked());
            let name_col = if over_any { t.danger } else { t.ink };
            avatar(&np, pos2(name_rect.left() + 20.0, name_rect.center().y), 10.0, &person.name);
            let g = trunc(&np, &person.name, if over_any { sb(13.0) } else { md(13.0) }, name_col, name_w - 100.0);
            crate::modern::put(&np, pos2(name_rect.left() + 38.0, name_rect.center().y - 8.0), g, name_col);
            let usage = if person.capacity_total > 0.0 { format!("{} of {} h", fmt_num(person.total), fmt_num(person.capacity_total)) }
                else if person.total > 0.0 { format!("{} h planned", fmt_num(person.total)) } else { "Free".into() };
            np.text(pos2(name_rect.left() + 38.0, name_rect.center().y + 10.0), Align2::LEFT_CENTER, usage, rg(11.0), if over_any { t.danger } else { t.ink3 });
            if person.capacity_total > 0.0 {
                let u = person.total / person.capacity_total;
                np.text(pos2(name_rect.right() - 12.0, name_rect.center().y), Align2::RIGHT_CENTER, format!("{}%", (u * 100.0).round() as i64), md(11.0), if u > 1.0 { t.danger } else { t.ink3 });
            }
            let nr = ui.interact(name_rect, Id::new(("wl_name", person.uid)), Sense::click());
            if nr.double_clicked() { self.res_sel = Some(self.proj.resources.iter().position(|r| r.uid == person.uid).unwrap_or(i)); self.actions.push(Action::SetView(View::Resources)); }
            let _ = nr.on_hover_text("Double-click to open this person in the People view");

            for w in 0..n {
                let x = x_of(w);
                if x + col_w < body.left() || x > body.right() { continue; }
                let cell = Rect::from_min_size(pos2(x + 2.0, y + 5.0), vec2(col_w - 4.0, row_h - 10.0)).intersect(body);
                if cell.width() < 2.0 { continue; }
                let (util, hours, over) = (person.util(w), person.hours[w], person.overbooked(w));
                let fill = cell_fill(util);
                if fill != t.surface { bp.rect_filled(cell, 6.0, fill); }
                let txt = hour_text(hours);
                if !txt.is_empty() {
                    let (font, col) = if over { (sb(12.0), t.danger) } else if util >= 0.995 { (sb(12.0), t.ink) } else { (md(12.0), t.ink2) };
                    bp.text(cell.center(), Align2::CENTER_CENTER, txt, font, col);
                }
                if pointer.is_some_and(|pp| cell.contains(pp)) {
                    let (cap, tasks) = (person.capacity[w], person.tasks[w].clone());
                    let head = format!("{}  ·  week of {}", person.name, wl.weeks[w].format("%-d %b"));
                    let load = if cap > 0.0 { format!("{} planned of {} available ({}%)", hour_text(hours), hour_text(cap), (util * 100.0).round() as i64) }
                        else if hours > 0.0 { format!("{} planned; no working time available", hour_text(hours)) } else { "No work planned".into() };
                    let over_text = over.then(|| format!("Overbooked by {}", hour_text(hours - cap)));
                    ui.interact(cell, Id::new(("wl_cell", person.uid, w)), Sense::hover()).on_hover_ui(move |ui| {
                        ui.label(RichText::new(head).strong()); ui.label(load);
                        if let Some(s) = over_text { ui.colored_label(t.danger, s); }
                        if !tasks.is_empty() { ui.separator(); for name in tasks.iter().take(7) { ui.label(format!("• {name}")); } if tasks.len() > 7 { ui.label(format!("+{} more", tasks.len() - 7)); } }
                    });
                }
            }
        }
        self.work_scroll_x = scrollbar(ui, Rect::from_min_max(pos2(body.left(), area.bottom() - 8.0), pos2(body.right(), area.bottom())), false, self.work_scroll_x, total_w, body.width(), "wl_hbar");
        self.work_scroll_y = scrollbar(ui, Rect::from_min_max(pos2(area.right() - 7.0, body.top()), pos2(area.right(), body.bottom())), true, self.work_scroll_y, content_h, body.height(), "wl_vbar");
        if content_h + 34.0 < body.height() { p.text(pos2(area.left() + 16.0, body.top() + content_h + 24.0), Align2::LEFT_CENTER, "Planned hours are spread evenly over each task's working days.", rg(11.5), t.ink3); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn jan(d: u32) -> NaiveDate { NaiveDate::from_ymd_opt(2026, 1, d).unwrap() }
    fn add_task(p: &mut Project, name: &str, days: f64, res: u32) -> usize {
        let (u, dur) = (p.alloc_uid(), (days * DAY_MIN as f64) as i64);
        let mut t = Task::new(u, name, dur); t.assignments = vec![Assignment::new(res, 1.0, dur)];
        p.tasks.push(t); p.tasks.len() - 1
    }
    fn setup(day: u32, tasks: &[(&str, f64)]) -> (Project, u32) {
        let mut p = Project::new_blank(jan(day));
        let u = p.alloc_res_uid(); p.resources.push(Resource::new(u, "Alex"));
        for &(name, days) in tasks { add_task(&mut p, name, days, u); }
        p.schedule(); (p, u)
    }
    fn load(wl: &Workload, u: u32) -> &PersonLoad { wl.people.iter().find(|x| x.uid == u).unwrap() }
    #[test] fn work_is_spread_over_the_weeks_it_runs() {
        let (p, alex) = setup(5, &[("Design", 2.0)]);
        let wl = compute(&p); let l = load(&wl, alex);
        assert_eq!(wl.weeks.len(), 1); assert!(!l.overbooked(0));
        assert!((l.hours[0] - 16.0).abs() < 1e-9, "16 hours of work, got {}", l.hours[0]);
        assert!((l.capacity[0] - 40.0).abs() < 1e-9, "a five-day week holds 40 hours");
    }
    #[test] fn the_kept_workload_follows_every_change_it_depends_on() {
        let (p, _) = setup(5, &[("Build", 5.0)]);
        let changes: [fn(&mut Project); 10] = [
            |p| p.tasks[0].name = "Build it".into(), |p| { p.tasks[0].duration *= 2; p.schedule(); },
            |p| p.tasks[0].assignments[0].work += 60, |p| p.tasks[0].assignments.clear(),
            |p| p.resources[0].max_units = 0.5, |p| p.resources[0].name = "Alexa".into(),
            |p| p.resources[0].kind = ResKind::Material, |p| p.calendars[0].week[3] = Some(vec![(480, 720)]),
            |p| p.calendars[0].exceptions.push(CalException { name: "Off".into(), from: p.start, to: p.start, periods: vec![] }),
            |p| p.start += Duration::days(7),
        ];
        for (k, ch) in changes.into_iter().enumerate() { let mut q = p.clone(); ch(&mut q); assert_ne!(inputs_key(&p), inputs_key(&q), "change {k}"); }
        let mut q = p.clone(); q.tasks[0].notes = "Ask first".into(); assert_eq!(inputs_key(&p), inputs_key(&q));
    }
    #[test] fn two_jobs_at_once_make_a_week_overbooked() {
        let (p, alex) = setup(5, &[("Build", 5.0), ("Document", 5.0)]);
        let wl = compute(&p); let l = load(&wl, alex);
        assert!(l.overbooked(0)); assert!((l.hours[0] - 80.0).abs() < 1e-9); assert_eq!(wl.overbooked_weeks(), 1);
    }
    #[test] fn a_task_ignoring_resource_calendars_uses_its_own() {
        let (mut p, alex) = setup(7, &[]);
        let (c, mon) = (p.ensure_resource_calendar(alex).unwrap(), jan(12));
        p.calendars.iter_mut().find(|x| x.uid == c).unwrap().exceptions.push(CalException { name: "Off".into(), from: mon, to: mon + Duration::days(1), periods: vec![] });
        let tc = p.alloc_cal_uid(); p.calendars.push(WorkCalendar::derived(tc, "Task", p.calendar_uid));
        let i = add_task(&mut p, "Build", 5.0, alex);
        (p.tasks[i].calendar, p.tasks[i].ignore_resource_calendar) = (Some(tc), true); p.schedule();
        assert_eq!(p.tasks[i].finish.date(), mon + Duration::days(1));
        let wl = compute(&p); let l = load(&wl, alex);
        assert!((l.hours[0] - 24.0).abs() < 1e-9 && (l.hours[1] - 16.0).abs() < 1e-9, "got {:?}", l.hours);
    }
    #[test] fn a_task_finishing_at_midnight_has_no_work_the_next_day() {
        let (mut p, alex) = setup(5, &[]);
        let tc = p.alloc_cal_uid();
        let mut day = WorkCalendar::derived(tc, "24 Hours", p.calendar_uid);
        day.week = std::array::from_fn(|_| Some(vec![(0, 1440)]));
        p.calendars.push(day); p.resources[0].calendar = Some(tc);
        let i = add_task(&mut p, "Watch", 3.0 * 1440.0 / DAY_MIN as f64, alex);
        (p.tasks[i].calendar, p.tasks[i].mode, p.tasks[i].manual_start) = (Some(tc), TaskMode::Manual, jan(8).and_hms_opt(0, 0, 0));
        p.schedule(); assert_eq!(p.tasks[i].finish, jan(11).and_hms_opt(0, 0, 0).unwrap());
        let wl = compute(&p); let l = load(&wl, alex);
        assert_eq!(wl.weeks.len(), 2); assert!((l.hours[0] - 72.0).abs() < 1e-6 && l.hours[1] == 0.0, "got {:?}", l.hours);
    }
}
