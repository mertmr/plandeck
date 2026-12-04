//! Resource Sheet, Network Diagram and Calendar views.

use crate::app::*;
use crate::gantt::*;
use crate::model::*;
use chrono::{Datelike, Duration, NaiveDate};
use egui::*;
use std::collections::HashMap;

const RES_COLS: [(&str, f32); 10] = [
    ("", 30.0),
    ("Resource Name", 200.0),
    ("Type", 80.0),
    ("Initials", 70.0),
    ("Group", 120.0),
    ("Max Units", 80.0),
    ("Std. Rate", 100.0),
    ("Cost/Use", 90.0),
    ("Work", 90.0),
    ("Cost", 110.0),
];

impl PlanApp {
    fn res_cell_text(&self, r: usize, c: usize, usage: &HashMap<u32, (f64, f64)>) -> String {
        let res = &self.proj.resources[r];
        let cur = &self.proj.currency;
        match c {
            1 => res.name.clone(),
            2 => res.kind.label().into(),
            3 => res.initials.clone(),
            4 => res.group.clone(),
            5 => {
                if res.kind == ResKind::Work {
                    format!("{}%", fmt_num(res.max_units * 100.0))
                } else {
                    String::new()
                }
            }
            6 => {
                if res.kind == ResKind::Work {
                    format!("{}/hr", money(res.rate, cur))
                } else {
                    money(res.rate, cur)
                }
            }
            7 => money(res.cost_per_use, cur),
            8 => format!("{} hrs", fmt_num(usage.get(&res.uid).map(|u| u.0).unwrap_or(0.0))),
            9 => money(usage.get(&res.uid).map(|u| u.1).unwrap_or(0.0), cur),
            _ => String::new(),
        }
    }

    fn res_usage(&self) -> HashMap<u32, (f64, f64)> {
        let mut m: HashMap<u32, (f64, f64)> = HashMap::new();
        for t in self.proj.tasks.iter().filter(|t| !t.summary) {
            let h = t.duration as f64 / 60.0;
            for u in &t.resources {
                if let Some(r) = self.proj.res_by_uid(*u) {
                    let e = m.entry(*u).or_default();
                    match r.kind {
                        ResKind::Work => {
                            e.0 += h;
                            e.1 += r.rate * h + r.cost_per_use;
                        }
                        _ => e.1 += r.rate + r.cost_per_use,
                    }
                }
            }
        }
        m
    }

    fn commit_res_edit(&mut self, row: usize, col: usize, text: &str) -> bool {
        let text = text.trim();
        if row >= self.proj.resources.len() {
            if col != 1 || text.is_empty() {
                return true;
            }
            self.checkpoint();
            let uid = self.proj.alloc_res_uid();
            self.proj.resources.push(Resource::new(uid, text));
            self.res_sel = Some(self.proj.resources.len() - 1);
            self.dirty = true;
            return true;
        }
        let num = |s: &str| -> Option<f64> {
            let cleaned: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',' || *c == '-').collect();
            cleaned.replace(',', "").parse::<f64>().ok()
        };
        self.checkpoint();
        let r = &mut self.proj.resources[row];
        match col {
            1 => {
                if text.is_empty() {
                    return false;
                }
                r.name = text.into();
            }
            2 => {
                let l = text.to_lowercase();
                r.kind = if l.starts_with('m') {
                    ResKind::Material
                } else if l.starts_with('c') {
                    ResKind::Cost
                } else {
                    ResKind::Work
                };
            }
            3 => r.initials = text.into(),
            4 => r.group = text.into(),
            5 => match num(text) {
                Some(v) if v > 0.0 => r.max_units = v / 100.0,
                _ => {
                    self.undo.pop();
                    self.status = "Max units is a percentage, e.g. 100%".into();
                    return false;
                }
            },
            6 => match num(text) {
                Some(v) if v >= 0.0 => r.rate = v,
                _ => {
                    self.undo.pop();
                    return false;
                }
            },
            7 => match num(text) {
                Some(v) if v >= 0.0 => r.cost_per_use = v,
                _ => {
                    self.undo.pop();
                    return false;
                }
            },
            _ => {}
        }
        self.changed();
        true
    }

    pub fn resource_sheet(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let strip = Rect::from_min_max(full.min, pos2(full.left() + 14.0, full.bottom()));
        draw_view_strip(ui, strip, View::Resources.label());
        let area = Rect::from_min_max(pos2(strip.right(), full.top()), pos2(full.right() - 12.0, full.bottom()));
        let p = ui.painter_at(area);
        let header = Rect::from_min_size(area.min, vec2(area.width(), 30.0));
        p.rect_filled(header, 0.0, HEADER_BG);
        let body = Rect::from_min_max(pos2(area.left(), header.bottom()), area.max);
        let bp = ui.painter_at(body);
        let usage = self.res_usage();
        let n = self.proj.resources.len();
        let mut xs = vec![];
        let mut x = area.left();
        for (t, w) in RES_COLS {
            xs.push((x, w));
            p.text(pos2(x + 5.0, header.center().y), Align2::LEFT_CENTER, t, FontId::proportional(12.5), TEXT);
            p.line_segment([pos2(x + w, area.top()), pos2(x + w, area.bottom())], Stroke::new(1.0, GRID));
            x += w;
        }
        p.line_segment([pos2(area.left(), header.bottom()), pos2(area.right(), header.bottom())], Stroke::new(1.0, GRID));
        bp.rect_filled(Rect::from_min_max(pos2(xs[0].0, body.top()), pos2(xs[0].0 + xs[0].1, body.bottom())), 0.0, HEADER_BG);

        if let Some(hp) = ui.ctx().pointer_hover_pos() {
            if area.contains(hp) && self.palette.is_none() && self.dialog.is_none() {
                let d = ui.input(|i| i.smooth_scroll_delta.y);
                self.res_scroll_y -= d;
            }
        }
        let content = (n as f32 + 2.0) * ROW_H;
        self.res_scroll_y = self.res_scroll_y.clamp(0.0, (content - body.height()).max(0.0));
        for k in 0..=n {
            let y = body.top() + k as f32 * ROW_H - self.res_scroll_y;
            if y > body.bottom() {
                break;
            }
            if k < n {
                let r = &self.proj.resources[k];
                if self.res_sel == Some(k) {
                    bp.rect_filled(Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), ROW_H)), 0.0, SEL_BG);
                }
                for (c, &(cx, cw)) in xs.iter().enumerate() {
                    let cell = Rect::from_min_size(pos2(cx, y), vec2(cw, ROW_H));
                    let cp = bp.with_clip_rect(cell.intersect(body));
                    if c == 0 {
                        if r.overallocated {
                            cp.text(cell.center(), Align2::CENTER_CENTER, "⚠", FontId::proportional(12.0), Color32::from_rgb(210, 50, 50));
                        }
                        continue;
                    }
                    let s = self.res_cell_text(k, c, &usage);
                    let col = if r.overallocated && c == 1 { Color32::from_rgb(200, 30, 30) } else { TEXT };
                    if c >= 5 {
                        cp.text(pos2(cell.right() - 6.0, cell.center().y), Align2::RIGHT_CENTER, s, FontId::proportional(13.0), col);
                    } else if r.overallocated && c == 1 {
                        bold_text(&cp, pos2(cell.left() + 5.0, cell.center().y), Align2::LEFT_CENTER, &s, 13.0, col);
                    } else {
                        cp.text(pos2(cell.left() + 5.0, cell.center().y), Align2::LEFT_CENTER, s, FontId::proportional(13.0), col);
                    }
                }
            }
            bp.line_segment([pos2(area.left(), y + ROW_H), pos2(area.right(), y + ROW_H)], Stroke::new(1.0, Color32::from_rgb(234, 234, 234)));
        }
        if n == 0 {
            bp.text(
                pos2(xs[1].0 + 5.0, body.top() + ROW_H * 2.5),
                Align2::LEFT_CENTER,
                "Click the first row to type a resource name (people, equipment or materials).",
                FontId::proportional(12.5),
                MUTED,
            );
        }

        let resp = ui.interact(body, ui.id().with("res_body"), Sense::click());
        let sy = self.res_scroll_y;
        let locate = |pos: Pos2| -> (usize, usize) {
            let k = ((pos.y - body.top() + sy) / ROW_H).floor().max(0.0) as usize;
            let c = xs.iter().position(|(cx, cw)| pos.x >= *cx && pos.x < cx + cw).unwrap_or(1);
            (k, c)
        };
        if resp.clicked() || resp.double_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let (k, c) = locate(pos);
                if k < n {
                    let already = self.res_sel == Some(k);
                    self.res_sel = Some(k);
                    if (already || resp.double_clicked()) && (1..=7).contains(&c) {
                        let text = self.res_cell_text(k, c, &usage).trim_end_matches("/hr").replace(['$', '%'], "").replace(&self.proj.currency, "");
                        let text = if c == 1 || c == 3 || c == 4 || c == 2 { self.res_cell_text(k, c, &usage) } else { text };
                        self.edit = Some(CellEdit { row: k, col: Col::Name, text, focused: false, resource: true, rcol: c as u8 });
                    }
                } else if k == n {
                    self.res_sel = None;
                    self.edit = Some(CellEdit { row: n, col: Col::Name, text: String::new(), focused: false, resource: true, rcol: 1 });
                }
            }
        }
        // editor
        if let Some(mut e) = self.edit.clone() {
            if !e.resource {
                return;
            }
            let c = e.rcol as usize;
            let y = body.top() + e.row as f32 * ROW_H - self.res_scroll_y;
            let (cx, cw) = xs[c.min(xs.len() - 1)];
            let cell = Rect::from_min_size(pos2(cx, y), vec2(cw, ROW_H));
            ui.painter().rect_filled(cell, 0.0, Color32::WHITE);
            ui.painter().rect_stroke(cell, 0.0, Stroke::new(1.5, GREEN), StrokeKind::Inside);
            let id = Id::new("plandeck_res_edit");
            let r = ui.put(
                cell.shrink(1.5),
                TextEdit::singleline(&mut e.text).id(id).frame(Frame::NONE).font(FontId::proportional(13.0)).margin(vec2(4.0, 3.0)),
            );
            if !e.focused {
                r.request_focus();
                e.focused = true;
            }
            let (esc, enter) = ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
            if esc {
                self.edit = None;
            } else if r.lost_focus() {
                self.edit = None;
                let was_new = e.row >= n;
                if self.commit_res_edit(e.row, c, &e.text.clone()) {
                    if was_new && enter && !e.text.trim().is_empty() {
                        let nn = self.proj.resources.len();
                        self.edit = Some(CellEdit { row: nn, col: Col::Name, text: String::new(), focused: false, resource: true, rcol: 1 });
                    }
                } else {
                    e.focused = false;
                    self.edit = Some(e);
                }
            } else {
                self.edit = Some(e);
            }
        }
    }

    // ------------------------------------------------------------------
    // Network diagram
    // ------------------------------------------------------------------

    pub fn network(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let strip = Rect::from_min_max(full.min, pos2(full.left() + 14.0, full.bottom()));
        draw_view_strip(ui, strip, View::Network.label());
        let area = Rect::from_min_max(pos2(strip.right(), full.top()), full.max);
        let p = ui.painter_at(area);
        p.rect_filled(area, 0.0, Color32::from_rgb(250, 250, 250));

        let tasks = &self.proj.tasks;
        let n = tasks.len();
        let leaves: Vec<usize> = (0..n).filter(|&i| !tasks[i].summary).collect();
        let idx: HashMap<u32, usize> = tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
        // predecessor leaves (summary predecessors expand to their leaves)
        let parents = self.proj.parents();
        let mut preds: HashMap<usize, Vec<(usize, LinkType)>> = HashMap::new();
        for &i in &leaves {
            let mut j = Some(i);
            while let Some(k) = j {
                for l in &tasks[k].preds {
                    if let Some(&pi) = idx.get(&l.pred) {
                        if tasks[pi].summary {
                            let end = self.proj.subtree_end(pi);
                            if let Some(last) = (pi + 1..end).rev().find(|&q| !tasks[q].summary) {
                                preds.entry(i).or_default().push((last, l.kind));
                            }
                        } else {
                            preds.entry(i).or_default().push((pi, l.kind));
                        }
                    }
                }
                j = parents[k];
            }
        }
        let mut depth: HashMap<usize, usize> = leaves.iter().map(|&i| (i, 0)).collect();
        for _ in 0..leaves.len().min(300) {
            let mut changed = false;
            for &i in &leaves {
                let d = preds.get(&i).map(|v| v.iter().map(|(p, _)| depth.get(p).copied().unwrap_or(0) + 1).max().unwrap_or(0)).unwrap_or(0);
                if depth[&i] != d {
                    depth.insert(i, d);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let (bw, bh, gx, gy) = (190.0, 84.0, 60.0, 22.0);
        let mut slot: HashMap<usize, usize> = HashMap::new();
        let mut pos: HashMap<usize, Pos2> = HashMap::new();
        for &i in &leaves {
            let d = depth[&i];
            let s = slot.entry(d).or_insert(0);
            pos.insert(i, pos2(area.left() + self.net_offset.x + d as f32 * (bw + gx), area.top() + self.net_offset.y + *s as f32 * (bh + gy)));
            *s += 1;
        }

        // pan / scroll
        let resp = ui.interact(area, ui.id().with("net"), Sense::click_and_drag());
        if resp.dragged() {
            self.net_offset += resp.drag_delta();
        }
        if resp.hovered() && self.palette.is_none() {
            let d = ui.input(|i| i.smooth_scroll_delta);
            self.net_offset += d;
        }

        let crit_on = true;
        // arrows
        for &i in &leaves {
            if let Some(v) = preds.get(&i) {
                for &(pi, _) in v {
                    let (Some(a), Some(b)) = (pos.get(&pi), pos.get(&i)) else { continue };
                    let from = pos2(a.x + bw, a.y + bh / 2.0);
                    let to = pos2(b.x, b.y + bh / 2.0);
                    let midx = from.x + gx / 2.0;
                    let col = if crit_on && tasks[pi].critical && tasks[i].critical { CRIT_BORDER } else { LINK };
                    p.add(Shape::line(vec![from, pos2(midx, from.y), pos2(midx, to.y), pos2(to.x - 1.0, to.y)], Stroke::new(1.2, col)));
                    p.add(Shape::convex_polygon(vec![to, pos2(to.x - 7.0, to.y - 4.0), pos2(to.x - 7.0, to.y + 4.0)], col, Stroke::NONE));
                }
            }
        }
        let mut clicked = None;
        let mut dbl = None;
        let pointer = resp.interact_pointer_pos();
        for &i in &leaves {
            let t = &tasks[i];
            let o = pos[&i];
            let r = Rect::from_min_size(o, vec2(bw, bh));
            if !r.intersects(area) {
                continue;
            }
            let selected = self.sel.contains(&i);
            let border = if t.critical { CRIT_BORDER } else if t.is_milestone() { SUMMARY } else { BAR_BORDER };
            let fill = if selected { SEL_BG } else if t.critical { Color32::from_rgb(253, 238, 236) } else { Color32::from_rgb(238, 245, 253) };
            p.rect_filled(r, 4.0, fill);
            p.rect_stroke(r, 4.0, Stroke::new(if selected { 2.5 } else { 1.5 }, border), StrokeKind::Inside);
            let cp = p.with_clip_rect(r.shrink(3.0));
            bold_text(&cp, r.left_top() + vec2(8.0, 12.0), Align2::LEFT_CENTER, &t.name, 12.5, TEXT);
            cp.line_segment([pos2(r.left() + 4.0, r.top() + 23.0), pos2(r.right() - 4.0, r.top() + 23.0)], Stroke::new(1.0, border));
            let small = FontId::proportional(11.5);
            cp.text(r.left_top() + vec2(8.0, 33.0), Align2::LEFT_CENTER, format!("Start: {}", t.start.format("%d %b %y")), small.clone(), TEXT);
            cp.text(r.left_top() + vec2(110.0, 33.0), Align2::LEFT_CENTER, format!("ID: {}", i + 1), small.clone(), TEXT);
            cp.text(r.left_top() + vec2(8.0, 49.0), Align2::LEFT_CENTER, format!("Finish: {}", t.finish.format("%d %b %y")), small.clone(), TEXT);
            cp.text(r.left_top() + vec2(110.0, 49.0), Align2::LEFT_CENTER, format!("Dur: {}", fmt_duration(t.duration)), small.clone(), TEXT);
            let res = self.proj.resource_names(t);
            cp.text(r.left_top() + vec2(8.0, 66.0), Align2::LEFT_CENTER, if res.is_empty() { "Res:".to_string() } else { format!("Res: {res}") }, small, TEXT);
            if t.percent >= 100 {
                p.line_segment([r.left_top(), r.right_bottom()], Stroke::new(1.0, border));
                p.line_segment([r.right_top(), r.left_bottom()], Stroke::new(1.0, border));
            } else if t.percent > 0 {
                p.line_segment([r.left_bottom(), r.right_top()], Stroke::new(1.0, border));
            }
            if let Some(pp) = pointer {
                if r.contains(pp) {
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                    if resp.double_clicked() {
                        dbl = Some(i);
                    }
                }
            }
        }
        if leaves.is_empty() {
            p.text(area.center(), Align2::CENTER_CENTER, "No tasks yet – add tasks in the Gantt Chart view.", FontId::proportional(14.0), MUTED);
        }
        p.text(
            area.right_bottom() - vec2(10.0, 10.0),
            Align2::RIGHT_BOTTOM,
            "Drag to pan · red boxes are on the critical path · X = complete, / = in progress",
            FontId::proportional(11.0),
            MUTED,
        );
        if let Some(i) = clicked {
            self.sel = vec![i];
        }
        if let Some(i) = dbl {
            self.sel = vec![i];
            self.actions.push(Action::TaskInfo);
        }
    }

    // ------------------------------------------------------------------
    // Calendar
    // ------------------------------------------------------------------

    pub fn calendar_view(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let strip = Rect::from_min_max(full.min, pos2(full.left() + 14.0, full.bottom()));
        draw_view_strip(ui, strip, View::Calendar.label());
        let area = Rect::from_min_max(pos2(strip.right() + 8.0, full.top() + 6.0), full.max - vec2(8.0, 6.0));
        let month = NaiveDate::from_ymd_opt(self.cal_month.year(), self.cal_month.month(), 1).unwrap();
        // navigation bar
        let nav = Rect::from_min_size(area.min, vec2(area.width(), 32.0));
        let mut nav_ui = ui.new_child(UiBuilder::new().max_rect(nav).layout(Layout::left_to_right(Align::Center)));
        if nav_ui.button("◀").clicked() {
            self.cal_month = month - Duration::days(1);
        }
        if nav_ui.button("Today").clicked() {
            self.cal_month = self.today;
        }
        if nav_ui.button("▶").clicked() {
            self.cal_month = month + Duration::days(32);
        }
        if nav_ui.button("Project start").clicked() {
            self.cal_month = self.proj.start_moment().date();
        }
        nav_ui.add_space(12.0);
        nav_ui.label(RichText::new(month.format("%B %Y").to_string()).size(18.0).color(GREEN_DARK));

        let grid = Rect::from_min_max(pos2(area.left(), nav.bottom() + 6.0), area.max);
        let p = ui.painter_at(grid);
        let day_h = 22.0;
        let cw = grid.width() / 7.0;
        for (k, dn) in ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].iter().enumerate() {
            let r = Rect::from_min_size(pos2(grid.left() + k as f32 * cw, grid.top()), vec2(cw, day_h));
            p.rect_filled(r, 0.0, HEADER_BG);
            p.text(r.center(), Align2::CENTER_CENTER, *dn, FontId::proportional(12.5), TEXT);
        }
        let first = week_start(month);
        let next_month = NaiveDate::from_ymd_opt(if month.month() == 12 { month.year() + 1 } else { month.year() }, if month.month() == 12 { 1 } else { month.month() + 1 }, 1).unwrap();
        let weeks = (((next_month - first).num_days() + 6) / 7) as usize;
        let wh = (grid.height() - day_h) / weeks as f32;
        let cal = self.proj.calendar();
        let tasks: Vec<usize> = (0..self.proj.tasks.len()).filter(|&i| !self.proj.tasks[i].summary).collect();
        let resp = ui.interact(grid, ui.id().with("calgrid"), Sense::click());
        let pointer = resp.interact_pointer_pos();
        let mut clicked = None;
        for w in 0..weeks {
            let ws = first + Duration::days(7 * w as i64);
            let we = ws + Duration::days(7);
            let top = grid.top() + day_h + w as f32 * wh;
            for d in 0..7 {
                let day = ws + Duration::days(d);
                let r = Rect::from_min_size(pos2(grid.left() + d as f32 * cw, top), vec2(cw, wh));
                let in_month = day.month() == month.month();
                let fill = if !in_month {
                    Color32::from_rgb(246, 246, 246)
                } else if !cal.is_work_day(day) {
                    Color32::from_rgb(242, 242, 242)
                } else {
                    Color32::WHITE
                };
                p.rect_filled(r, 0.0, fill);
                p.rect_stroke(r, 0.0, Stroke::new(1.0, GRID), StrokeKind::Inside);
                let col = if day == self.today { GREEN } else if in_month { TEXT } else { MUTED };
                p.text(r.right_top() + vec2(-6.0, 10.0), Align2::RIGHT_CENTER, day.format("%-d").to_string(), FontId::proportional(12.0), col);
                if day == self.today {
                    p.rect_stroke(r.shrink(1.0), 0.0, Stroke::new(2.0, GREEN), StrokeKind::Inside);
                }
            }
            // tasks overlapping this week, assigned to lanes
            let mut lanes: Vec<i64> = vec![];
            let lane_h = 18.0;
            let max_lanes = ((wh - 22.0) / lane_h).floor().max(0.0) as usize;
            let mut hidden = [0usize; 7];
            for &i in &tasks {
                let t = &self.proj.tasks[i];
                let s = t.start.date();
                let f = t.finish.date();
                if f < ws || s >= we {
                    continue;
                }
                let a = (s.max(ws) - ws).num_days();
                let b = (f.min(we - Duration::days(1)) - ws).num_days();
                let lane = lanes.iter().position(|&end| end < a).unwrap_or(lanes.len());
                if lane == lanes.len() {
                    lanes.push(b);
                } else {
                    lanes[lane] = b;
                }
                if lane >= max_lanes {
                    for d in a..=b {
                        hidden[d as usize] += 1;
                    }
                    continue;
                }
                let y = top + 20.0 + lane as f32 * lane_h;
                let x0 = grid.left() + a as f32 * cw + 3.0;
                let x1 = grid.left() + (b + 1) as f32 * cw - 3.0;
                let r = Rect::from_min_max(pos2(x0, y), pos2(x1, y + lane_h - 3.0));
                let selected = self.sel.contains(&i);
                if t.is_milestone() {
                    diamond(&p, pos2(x0 + 6.0, r.center().y), 5.0, SUMMARY);
                    let cp = p.with_clip_rect(r);
                    bold_text(&cp, pos2(x0 + 14.0, r.center().y), Align2::LEFT_CENTER, &t.name, 11.5, TEXT);
                } else {
                    let (fill, border) = if self.show_critical && t.critical { (CRIT, CRIT_BORDER) } else { (BAR, BAR_BORDER) };
                    p.rect_filled(r, 3.0, fill);
                    p.rect_stroke(r, 3.0, Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { Color32::BLACK } else { border }), StrokeKind::Inside);
                    let cp = p.with_clip_rect(r.shrink(2.0));
                    cp.text(pos2(r.left() + 5.0, r.center().y), Align2::LEFT_CENTER, &t.name, FontId::proportional(11.5), TEXT);
                }
                if let Some(pp) = pointer {
                    if r.contains(pp) {
                        clicked = Some(i);
                    }
                }
            }
            for (d, h) in hidden.iter().enumerate() {
                if *h > 0 {
                    p.text(
                        pos2(grid.left() + d as f32 * cw + 6.0, top + wh - 9.0),
                        Align2::LEFT_CENTER,
                        format!("+{h} more"),
                        FontId::proportional(11.0),
                        MUTED,
                    );
                }
            }
        }
        if let Some(i) = clicked {
            if resp.clicked() {
                self.sel = vec![i];
            }
            if resp.double_clicked() {
                self.sel = vec![i];
                self.actions.push(Action::TaskInfo);
            }
        }
    }
}
