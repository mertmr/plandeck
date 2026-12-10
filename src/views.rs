//! Resource Sheet, Network Diagram and Calendar views.

use crate::{app::*, gantt::*, icons::{draw as icon, Icon}, model::*, modern::{avatar, md, put, rg, sb, shadow, trunc}};
use chrono::{Datelike, Duration, NaiveDate};
use egui::*;
use std::{collections::{HashMap, VecDeque}, sync::Arc};

const RES_COLS: [(&str, f32); 10] = [
    ("", 30.0), ("Resource Name", 200.0), ("Type", 80.0), ("Initials", 70.0), ("Group", 120.0),
    ("Max Units", 80.0), ("Std. Rate", 100.0), ("Cost/Use", 90.0), ("Work", 90.0), ("Cost", 110.0),
];

struct NetLayout { leaves: Vec<usize>, preds: Vec<Vec<(usize, LinkType)>>, depth: Vec<usize> }

fn net_key(p: &Project) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for t in &p.tasks { (t.uid, t.level, t.summary, t.preds.len()).hash(&mut h); for l in &t.preds { (l.pred, l.kind).hash(&mut h); } }
    h.finish()
}

fn net_layout(p: &Project) -> NetLayout {
    let (tasks, n, parents) = (&p.tasks, p.tasks.len(), p.parents());
    let leaves: Vec<usize> = (0..n).filter(|&i| !tasks[i].summary).collect();
    let idx: HashMap<u32, usize> = tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
    let last_leaf: Vec<Option<usize>> = (0..n).map(|i| tasks[i].summary.then(|| (i + 1..p.subtree_end(i)).rev().find(|&q| !tasks[q].summary)).flatten()).collect();
    let mut preds: Vec<Vec<(usize, LinkType)>> = vec![vec![]; n];
    for &i in &leaves {
        let mut j = Some(i);
        while let Some(k) = j {
            for l in &tasks[k].preds { if let Some(src) = idx.get(&l.pred).and_then(|&pi| if tasks[pi].summary { last_leaf[pi] } else { Some(pi) }) { preds[i].push((src, l.kind)); } }
            j = parents[k];
        }
    }
    let (mut succs, mut waiting, mut depth, mut placed) = (vec![vec![]; n], vec![0usize; n], vec![0usize; n], vec![false; n]);
    for &i in &leaves { for &(pi, _) in &preds[i] { succs[pi].push(i); waiting[i] += 1; } }
    let mut queue: VecDeque<usize> = leaves.iter().copied().filter(|&i| waiting[i] == 0).collect();
    while let Some(i) = queue.pop_front() {
        placed[i] = true;
        for &s in &succs[i] { depth[s] = depth[s].max(depth[i] + 1); waiting[s] -= 1; if waiting[s] == 0 { queue.push_back(s); } }
    }
    for &i in &leaves { if !placed[i] { depth[i] = preds[i].iter().map(|&(q, _)| depth[q] + 1).max().unwrap_or(depth[i]); } }
    NetLayout { leaves, preds, depth }
}

fn net_layout_cached(ctx: &Context, p: &Project) -> Arc<NetLayout> {
    let (id, key) = (Id::new("net_layout_cache"), net_key(p));
    if let Some((_, l)) = ctx.data_mut(|d| d.get_temp::<(u64, Arc<NetLayout>)>(id)).filter(|(k, _)| *k == key) { return l; }
    let l = Arc::new(net_layout(p)); ctx.data_mut(|d| d.insert_temp(id, (key, l.clone()))); l
}

impl PlanApp {
    fn res_cell_text(&self, r: usize, c: usize, usage: &HashMap<u32, (f64, f64)>) -> String {
        let (res, cur) = (&self.proj.resources[r], &self.proj.currency);
        let u = usage.get(&res.uid).copied().unwrap_or((0.0, 0.0));
        match c {
            1 => res.name.clone(), 2 => res.kind.label().into(), 3 => res.initials.clone(), 4 => res.group.clone(),
            5 => if res.kind == ResKind::Work { format!("{}%", fmt_num(res.max_units * 100.0)) } else { String::new() },
            6 => if res.kind == ResKind::Work { format!("{}/hr", money(res.rate, cur)) } else { money(res.rate, cur) },
            7 => money(res.cost_per_use, cur), 8 => format!("{} hrs", fmt_num(u.0)), 9 => money(u.1, cur), _ => String::new(),
        }
    }

    fn res_usage(&self) -> HashMap<u32, (f64, f64)> {
        let mut m: HashMap<u32, (f64, f64)> = HashMap::new();
        for a in self.proj.tasks.iter().filter(|t| !t.summary).flat_map(|t| &t.assignments) {
            if let Some(r) = self.proj.res_by_uid(a.res) {
                let (e, h) = (m.entry(a.res).or_default(), a.work as f64 / 60.0);
                match r.kind { ResKind::Work => { e.0 += h; e.1 += r.rate * h + r.cost_per_use; } ResKind::Material => e.1 += r.rate * a.units + r.cost_per_use, ResKind::Cost => e.1 += r.rate + r.cost_per_use }
            }
        }
        m
    }

    pub(crate) fn commit_res_edit(&mut self, row: usize, col: usize, text: &str) -> bool {
        let text = text.trim();
        if row >= self.proj.resources.len() {
            if col != 1 || text.is_empty() { return true; }
            self.checkpoint();
            let uid = self.proj.alloc_res_uid();
            self.proj.resources.push(Resource::new(uid, text)); self.proj.ensure_resource_calendar(uid);
            (self.res_sel, self.dirty) = (Some(self.proj.resources.len() - 1), true);
            return true;
        }
        if col == 1 && text.is_empty() { return false; }
        let num = if (5..=7).contains(&col) {
            let cleaned: String = text.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-')).collect();
            let v = cleaned.replace(',', "").parse::<f64>().ok().filter(|&v| if col == 5 { v > 0.0 } else { v >= 0.0 });
            if v.is_none() { if col == 5 { self.status = "Max units is a percentage, e.g. 100%".into(); } return false; }
            v
        } else { None };
        self.checkpoint();
        let r = &mut self.proj.resources[row];
        match col {
            1 => {
                let old = std::mem::replace(&mut r.name, text.into());
                if let Some(c) = r.calendar.and_then(|c| self.proj.calendars.iter_mut().find(|x| x.uid == c)).filter(|c| c.name == old) { c.name = text.into(); }
            }
            2 => r.kind = match text.to_lowercase().chars().next() { Some('m') => ResKind::Material, Some('c') => ResKind::Cost, _ => ResKind::Work },
            3 => r.initials = text.into(), 4 => r.group = text.into(),
            5 => r.max_units = num.unwrap() / 100.0, 6 => r.rate = num.unwrap(), 7 => r.cost_per_use = num.unwrap(), _ => {}
        }
        self.changed(); true
    }

    pub fn resource_sheet(&mut self, ui: &mut Ui) {
        let (th, full) = (th(), ui.available_rect_before_wrap()); ui.allocate_rect(full, Sense::hover());
        let (area, line) = (Rect::from_min_max(pos2(full.left() + 6.0, full.top()), pos2(full.right() - 12.0, full.bottom())), Stroke::new(1.0, th.line));
        let (p, header) = (ui.painter_at(area), Rect::from_min_size(area.min, vec2(area.width(), HEADER_H)));
        p.rect_filled(header.expand2(vec2(20.0, 0.0)), 0.0, th.sunken);
        let (body, usage, n) = (Rect::from_min_max(pos2(area.left(), header.bottom()), area.max), self.res_usage(), self.proj.resources.len());
        let (bp, mut xs, mut x) = (ui.painter_at(body), Vec::with_capacity(RES_COLS.len()), area.left());
        for (ci, (t, w)) in RES_COLS.into_iter().enumerate() {
            xs.push((x, w));
            if x > area.left() + 1.0 && w > 40.0 {
                let hp = p.with_clip_rect(Rect::from_min_size(pos2(x, header.top()), vec2(w, header.height())));
                let g = trunc(&hp, t, md(12.5), th.ink2, w - 12.0);
                hp.galley(pos2(if ci >= 5 { x + w - 8.0 - g.size().x } else { x + 8.0 }, header.center().y - g.size().y / 2.0), g, th.ink2);
            }
            p.line_segment([pos2(x + w, area.top() + 12.0), pos2(x + w, header.bottom() - 12.0)], line); x += w;
        }
        p.line_segment([pos2(area.left(), header.bottom()), pos2(area.right(), header.bottom())], line);
        bp.rect_filled(Rect::from_min_max(pos2(xs[0].0, body.top()), pos2(xs[0].0 + xs[0].1, body.bottom())), 0.0, th.surface);
        if ui.ctx().pointer_hover_pos().is_some_and(|hp| area.contains(hp)) && self.palette.is_none() && self.dialog.is_none() { self.res_scroll_y -= ui.input(|i| i.smooth_scroll_delta.y); }
        self.res_scroll_y = self.res_scroll_y.clamp(0.0, ((n as f32 + 2.0) * ROW_H - body.height()).max(0.0));
        for k in 0..=n {
            let y = body.top() + k as f32 * ROW_H - self.res_scroll_y;
            if y > body.bottom() { break; }
            if k < n {
                let r = &self.proj.resources[k];
                if self.res_sel == Some(k) {
                    bp.rect_filled(Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), ROW_H)), 0.0, th.accent_soft);
                    bp.rect_filled(Rect::from_min_size(pos2(area.left(), y), vec2(3.0, ROW_H)), 0.0, th.accent);
                }
                for (c, &(cx, cw)) in xs.iter().enumerate() {
                    let cell = Rect::from_min_size(pos2(cx, y), vec2(cw, ROW_H));
                    let cp = bp.with_clip_rect(cell.intersect(body));
                    if c == 0 { if r.overallocated { icon(&cp, Icon::Alert, cell.center(), 13.0, th.danger); } continue; }
                    let s = self.res_cell_text(k, c, &usage);
                    match c {
                        1 => {
                            avatar(&cp, pos2(cell.left() + 19.0, cell.center().y), 10.0, &r.name);
                            let (f, col) = if r.overallocated { (sb(13.5), th.danger) } else { (md(13.5), th.ink) };
                            cp.text(pos2(cell.left() + 36.0, cell.center().y), Align2::LEFT_CENTER, s, f, col);
                        }
                        2 => {
                            let g = cp.layout_no_wrap(s, md(11.5), th.ink2);
                            let pr = Rect::from_min_size(pos2(cell.left() + 8.0, cell.center().y - 10.0), vec2(g.size().x + 14.0, 20.0));
                            cp.rect_filled(pr, 6.0, th.chip); cp.galley(pos2(pr.left() + 7.0, pr.center().y - g.size().y / 2.0), g, th.ink2);
                        }
                        5.. => { cp.text(pos2(cell.right() - 8.0, cell.center().y), Align2::RIGHT_CENTER, s, rg(13.5), th.ink); }
                        _ => { cp.text(pos2(cell.left() + 8.0, cell.center().y), Align2::LEFT_CENTER, s, rg(13.5), if c == 3 { th.ink2 } else { th.ink }); }
                    }
                }
            }
            bp.line_segment([pos2(area.left(), y + ROW_H), pos2(area.right(), y + ROW_H)], line);
        }
        if n == 0 { bp.text(pos2(xs[1].0 + 5.0, body.top() + ROW_H * 2.5), Align2::LEFT_CENTER, "Click the first row to type a resource name (people, equipment or materials).", FontId::proportional(12.5), th.ink2); }
        let resp = ui.interact(body, ui.id().with("res_body"), Sense::click());
        if let Some(pos) = (resp.clicked() || resp.double_clicked()).then(|| resp.interact_pointer_pos()).flatten() {
            let (k, c) = (((pos.y - body.top() + self.res_scroll_y) / ROW_H).floor().max(0.0) as usize, xs.iter().position(|(cx, cw)| pos.x >= *cx && pos.x < cx + cw).unwrap_or(1));
            if k < n {
                let already = self.res_sel == Some(k); self.res_sel = Some(k);
                if (already || resp.double_clicked()) && (1..=7).contains(&c) {
                    let raw = self.res_cell_text(k, c, &usage);
                    let text = if c >= 5 { raw.trim_end_matches("/hr").replace(['$', '%'], "").replace(&self.proj.currency, "") } else { raw };
                    self.edit = Some(CellEdit { row: k, col: Col::Name, text, focused: false, resource: true, rcol: c as u8 });
                }
            } else if k == n { (self.res_sel, self.edit) = (None, Some(CellEdit { row: n, col: Col::Name, text: String::new(), focused: false, resource: true, rcol: 1 })); }
        }
        if let Some(e) = self.edit.clone().filter(|e| e.resource) {
            let (cx, cw) = xs[(e.rcol as usize).min(xs.len() - 1)];
            self.run_cell_editor(ui, Rect::from_min_size(pos2(cx, body.top() + e.row as f32 * ROW_H - self.res_scroll_y), vec2(cw, ROW_H)), e, CellLook::classic(13.0));
        }
    }

    pub fn network(&mut self, ui: &mut Ui) {
        let (th, full) = (th(), ui.available_rect_before_wrap()); ui.allocate_rect(full, Sense::hover());
        let area = Rect::from_min_max(pos2(full.left() + 6.0, full.top()), full.max);
        let p = ui.painter_at(area); p.rect_filled(area, 0.0, th.sunken);
        let (step, ox, oy) = (24.0, self.net_offset.x.rem_euclid(24.0), self.net_offset.y.rem_euclid(24.0));
        let mut y = area.top() + oy;
        while y < area.bottom() { let mut x = area.left() + ox; while x < area.right() { p.circle_filled(pos2(x, y), 1.0, th.line_strong); x += step; } y += step; }
        let (phases, tasks, layout) = (self.phase_colors(), &self.proj.tasks, net_layout_cached(ui.ctx(), &self.proj));
        let ((leaves, preds, depth), (bw, bh, gx, gy)) = ((&layout.leaves, &layout.preds, &layout.depth), (236.0, 96.0, 56.0, 22.0));
        let (mut slot, mut pos): (HashMap<usize, usize>, Vec<Pos2>) = (HashMap::new(), vec![Pos2::ZERO; tasks.len()]);
        for &i in leaves {
            let s = slot.entry(depth[i]).or_insert(0);
            pos[i] = pos2(area.left() + self.net_offset.x + depth[i] as f32 * (bw + gx), area.top() + self.net_offset.y + *s as f32 * (bh + gy)); *s += 1;
        }
        let resp = ui.interact(area, ui.id().with("net"), Sense::click_and_drag());
        if resp.dragged() { self.net_offset += resp.drag_delta(); }
        if resp.hovered() && self.palette.is_none() { self.net_offset += ui.input(|i| i.smooth_scroll_delta); }
        for &i in leaves {
            for &(pi, _) in &preds[i] {
                let (from, to) = (pos2(pos[pi].x + bw, pos[pi].y + bh / 2.0), pos2(pos[i].x, pos[i].y + bh / 2.0));
                let midx = from.x + gx / 2.0;
                if !Rect::from_two_pos(from, to).union(Rect::from_two_pos(pos2(midx, from.y), to)).expand(8.0).intersects(area) { continue; }
                let col = if tasks[pi].critical && tasks[i].critical { th.danger } else { th.link };
                p.add(Shape::line(vec![from, pos2(midx, from.y), pos2(midx, to.y), pos2(to.x - 1.0, to.y)], Stroke::new(1.5, col)));
                p.add(Shape::convex_polygon(vec![to, pos2(to.x - 7.0, to.y - 4.0), pos2(to.x - 7.0, to.y + 4.0)], col, Stroke::NONE));
            }
        }
        let (mut clicked, mut dbl, pointer) = (None, None, resp.interact_pointer_pos());
        for &i in leaves {
            let (t, r) = (&tasks[i], Rect::from_min_size(pos[i], vec2(bw, bh)));
            if !r.intersects(area) { continue; }
            let (selected, stripe) = (self.sel.contains(&i), if t.critical { th.danger } else if t.percent >= 100 { th.success } else { phases[i] });
            shadow(&p, r, 10.0, 8, 2);
            let border = if selected { th.accent } else if t.critical { mix(th.danger, th.surface, 0.4) } else { th.line };
            p.rect(r, 10.0, if selected { th.accent_soft } else { th.surface }, Stroke::new(if selected { 2.0 } else { 1.0 }, border), StrokeKind::Inside);
            let cp = p.with_clip_rect(r.shrink(1.0));
            cp.rect_filled(Rect::from_min_size(r.min, vec2(4.0, bh)), CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 }, stripe);
            cp.galley(r.left_top() + vec2(14.0, 10.0), trunc(&cp, &t.name, sb(13.0), th.ink, bw - 60.0), th.ink);
            cp.text(r.right_top() + vec2(-12.0, 18.0), Align2::RIGHT_CENTER, format!("#{}", i + 1), md(11.0), th.ink3);
            let res = self.proj.resource_names(t);
            for (x, kw, y, k, v) in [(14.0, 40.0, 40.0, "Start", t.start.format("%b %-d").to_string()), (116.0, 30.0, 40.0, "Dur", self.proj.fmt_dur(t.duration)), (14.0, 40.0, 58.0, "Finish", t.finish.format("%b %-d").to_string()), (116.0, 30.0, 58.0, "Res", if res.is_empty() { "–".into() } else { res })] {
                cp.text(r.left_top() + vec2(x, y), Align2::LEFT_CENTER, k, md(10.5), th.ink3);
                put(&cp, r.left_top() + vec2(x + kw, y), trunc(&cp, &v, rg(11.5), th.ink, bw - x - kw - 12.0), th.ink);
            }
            let bar = Rect::from_min_size(pos2(r.left() + 14.0, r.bottom() - 16.0), vec2(bw - 64.0, 4.0));
            cp.rect_filled(bar, 2.0, th.chip);
            if t.percent > 0 { cp.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * t.percent as f32 / 100.0).max(4.0), 4.0)), 2.0, stripe); }
            cp.text(pos2(r.right() - 12.0, bar.center().y), Align2::RIGHT_CENTER, format!("{}%", t.percent), md(10.5), th.ink2);
            let mark = Stroke::new(1.0, stripe.gamma_multiply(0.35));
            if t.percent >= 100 { cp.line_segment([r.left_top() + vec2(6.0, 6.0), r.right_bottom() - vec2(6.0, 6.0)], mark); }
            if t.percent > 0 { cp.line_segment([pos2(r.left() + 6.0, r.bottom() - 6.0), pos2(r.right() - 6.0, r.top() + 6.0)], mark); }
            if pointer.is_some_and(|pp| r.contains(pp)) { if resp.clicked() { clicked = Some(i); } if resp.double_clicked() { dbl = Some(i); } }
        }
        if leaves.is_empty() { p.text(area.center(), Align2::CENTER_CENTER, "No tasks yet – add tasks in the Gantt Chart view.", FontId::proportional(14.0), th.ink2); }
        let g = p.layout_no_wrap("Drag to pan  ·  X = complete, / = in progress".into(), rg(11.5), th.ink2);
        let pill = Rect::from_min_size(area.right_bottom() - g.size() - vec2(32.0, 26.0), g.size() + vec2(20.0, 12.0));
        p.rect(pill, 8.0, th.surface, Stroke::new(1.0, th.line), StrokeKind::Inside); p.galley(pill.min + vec2(10.0, 6.0), g, th.ink2);
        if let Some(i) = clicked { self.sel = vec![i]; }
        if let Some(i) = dbl { self.sel = vec![i]; self.actions.push(Action::TaskInfo); }
    }

    pub fn calendar_view(&mut self, ui: &mut Ui) {
        let (th, full) = (th(), ui.available_rect_before_wrap()); ui.allocate_rect(full, Sense::hover());
        let (grid, month, line) = (Rect::from_min_max(pos2(full.left() + 6.0, full.top()), full.max), NaiveDate::from_ymd_opt(self.cal_month.year(), self.cal_month.month(), 1).unwrap(), Stroke::new(1.0, th.line));
        let (p, day_h, phases, filtering, cw) = (ui.painter_at(grid), 34.0, self.phase_colors(), self.filtering(), grid.width() / 7.0);
        for (k, dn) in ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].iter().enumerate() {
            let r = Rect::from_min_size(pos2(grid.left() + k as f32 * cw, grid.top()), vec2(cw, day_h));
            p.rect_filled(r, 0.0, th.sunken); p.text(r.center(), Align2::CENTER_CENTER, if cw > 110.0 { *dn } else { &dn[..3] }, md(12.0), th.ink2);
        }
        let first = week_start(month);
        let next_month = NaiveDate::from_ymd_opt(month.year() + i32::from(month.month() == 12), if month.month() == 12 { 1 } else { month.month() + 1 }, 1).unwrap();
        let weeks = (((next_month - first).num_days() + 6) / 7) as usize;
        let (wh, cal) = ((grid.height() - day_h) / weeks as f32, self.proj.calendar());
        let tasks: Vec<usize> = (0..self.proj.tasks.len()).filter(|&i| !self.proj.tasks[i].summary && (!filtering || self.task_matches(i)) && !self.done_hidden(i)).collect();
        let resp = ui.interact(grid, ui.id().with("calgrid"), Sense::click());
        let (pointer, mut clicked) = (resp.interact_pointer_pos(), None);
        for w in 0..weeks {
            let (ws, top) = (first + Duration::days(7 * w as i64), grid.top() + day_h + w as f32 * wh);
            let we = ws + Duration::days(7);
            for d in 0..7 {
                let (day, r) = (ws + Duration::days(d), Rect::from_min_size(pos2(grid.left() + d as f32 * cw, top), vec2(cw, wh)));
                let in_month = day.month() == month.month();
                p.rect_filled(r, 0.0, if !in_month { th.sunken } else if !cal.is_work_day(day) { th.weekend } else { th.surface });
                p.line_segment([r.left_top(), r.right_top()], line); if d > 0 { p.line_segment([r.left_top(), r.left_bottom()], line); }
                let (nc, label) = (pos2(r.left() + 16.0, r.top() + 14.0), day.format(if day.day() == 1 { "%b %-d" } else { "%-d" }).to_string());
                if day == self.today {
                    let g = p.layout_no_wrap(label, sb(11.5), th.on_accent);
                    let pw = (g.size().x + 12.0).max(22.0);
                    let pr = Rect::from_center_size(pos2(nc.x - 6.0 + pw / 2.0, nc.y), vec2(pw, 22.0));
                    p.rect_filled(pr, 11.0, th.accent); p.galley(pr.center() - g.size() / 2.0, g, th.on_accent);
                } else { p.text(pos2(nc.x - 5.0, nc.y), Align2::LEFT_CENTER, label, md(12.0), if in_month { th.ink } else { th.ink3 }); }
            }
            let (mut lanes, lane_h, mut hidden): (Vec<i64>, f32, [usize; 7]) = (vec![], 22.0, [0; 7]);
            let max_lanes = ((wh - 34.0) / lane_h).floor().max(0.0) as usize;
            for &i in &tasks {
                let t = &self.proj.tasks[i];
                let (s, f) = (t.start.date(), crate::report::finish_day(t.start, t.finish));
                if f < ws || s >= we { continue; }
                let (a, b) = ((s.max(ws) - ws).num_days(), (f.min(we - Duration::days(1)) - ws).num_days());
                let lane = lanes.iter().position(|&end| end < a).unwrap_or(lanes.len());
                if lane == lanes.len() { lanes.push(b); } else { lanes[lane] = b; }
                if lane >= max_lanes { for d in a..=b { hidden[d as usize] += 1; } continue; }
                let (y, x0, x1) = (top + 28.0 + lane as f32 * lane_h, grid.left() + a as f32 * cw + 3.0, grid.left() + (b + 1) as f32 * cw - 3.0);
                let (r, pc) = (Rect::from_min_max(pos2(x0, y), pos2(x1, y + lane_h - 3.0)), if self.show_critical && t.critical { th.danger } else { phases[i] });
                if t.is_milestone() {
                    diamond(&p, pos2(x0 + 7.0, r.center().y), 5.5, pc);
                    p.with_clip_rect(r).text(pos2(x0 + 17.0, r.center().y), Align2::LEFT_CENTER, &t.name, sb(11.5), th.ink);
                } else {
                    let (sh, eh) = (if s >= ws { 6 } else { 0 }, if f < we { 6 } else { 0 });
                    let rad = CornerRadius { nw: sh, sw: sh, ne: eh, se: eh };
                    p.rect_filled(r, rad, mix(th.surface, pc, if th.dark { 0.3 } else { 0.16 }));
                    if sh > 0 { p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, pc); }
                    if self.sel.contains(&i) { p.rect_stroke(r, rad, Stroke::new(1.5, th.accent), StrokeKind::Inside); }
                    let ink = if t.percent >= 100 { th.ink3 } else if th.dark { mix(pc, Color32::WHITE, 0.55) } else { mix(pc, Color32::BLACK, 0.45) };
                    p.with_clip_rect(r.shrink(2.0)).text(pos2(r.left() + 9.0, r.center().y), Align2::LEFT_CENTER, &t.name, md(11.5), ink);
                }
                if pointer.is_some_and(|pp| r.contains(pp)) { clicked = Some(i); }
            }
            for (d, &h) in hidden.iter().enumerate().filter(|(_, &h)| h > 0) { p.text(pos2(grid.left() + d as f32 * cw + 6.0, top + wh - 9.0), Align2::LEFT_CENTER, format!("+{h} more"), md(11.0), th.ink2); }
        }
        if let Some(i) = clicked { if resp.clicked() { self.sel = vec![i]; } if resp.double_clicked() { self.sel = vec![i]; self.actions.push(Action::TaskInfo); } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plan(names: &[(&str, u32)]) -> Project {
        let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 1, 5).unwrap());
        for &(name, level) in names { let uid = p.alloc_uid(); let mut t = Task::new(uid, name, DAY_MIN); t.level = level; p.tasks.push(t); }
        p.schedule(); p
    }
    fn link(p: &mut Project, from: usize, to: usize) { let pred = p.tasks[from].uid; p.tasks[to].preds.push(crate::model::Link { pred, kind: LinkType::FS, lag: 0 }); }
    #[test] fn network_columns_follow_the_longest_chain() {
        let mut p = plan(&[("A", 1), ("B", 1), ("C", 1), ("D", 1), ("P", 1), ("E", 2), ("F", 2), ("G", 1)]);
        p.tasks[4].summary = true; for (a, b) in [(0, 1), (1, 3), (0, 3), (3, 5), (4, 7)] { link(&mut p, a, b); }
        let l = net_layout(&p);
        assert_eq!(l.leaves, vec![0, 1, 2, 3, 5, 6, 7]); assert_eq!((l.depth[0], l.depth[1], l.depth[2], l.depth[3]), (0, 1, 0, 2));
        assert_eq!((l.depth[5], l.depth[6], l.depth[7]), (3, 0, 1)); assert_eq!(l.preds[7], vec![(6, LinkType::FS)]);
    }
    #[test] fn an_empty_resource_name_takes_no_undo_step() {
        let mut p = plan(&[("A", 1)]); let u = p.alloc_res_uid(); p.resources.push(Resource::new(u, "Ann"));
        let mut app = crate::chart::test_app(p); app.checkpoint(); app.undo.clear(); app.redo.push(app.proj.clone());
        assert!(!app.commit_res_edit(0, 1, "  ")); assert_eq!((app.undo.len(), app.redo.len()), (0, 1)); assert_eq!(app.proj.resources[0].name, "Ann");
    }
    #[test] fn network_layout_survives_a_loop() {
        let mut p = plan(&[("A", 1), ("B", 1), ("C", 1)]); for (a, b) in [(0, 1), (1, 2), (2, 1)] { link(&mut p, a, b); }
        let l = net_layout(&p); assert_eq!(l.depth[0], 0); assert!(l.depth[1] >= 1 && l.depth[2] >= 1);
    }
}
