//! Resource Sheet, Network Diagram and Calendar views.

use crate::app::*;
use crate::gantt::*;
use crate::model::*;
use chrono::{Datelike, Duration, NaiveDate};
use egui::*;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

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

/// Where the Network Diagram puts each task: the tasks drawn (leaves), the leaves each one
/// comes after (summary predecessors expand to their last leaf) and its column.
struct NetLayout {
    leaves: Vec<usize>,
    preds: Vec<Vec<(usize, LinkType)>>,
    depth: Vec<usize>,
}

/// What `net_layout` reads from the plan, hashed: the outline and the links.
fn net_key(p: &Project) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for t in &p.tasks {
        (t.uid, t.level, t.summary, t.preds.len()).hash(&mut h);
        for l in &t.preds {
            (l.pred, l.kind).hash(&mut h);
        }
    }
    h.finish()
}

fn net_layout(p: &Project) -> NetLayout {
    let tasks = &p.tasks;
    let n = tasks.len();
    let leaves: Vec<usize> = (0..n).filter(|&i| !tasks[i].summary).collect();
    let idx: HashMap<u32, usize> = tasks.iter().enumerate().map(|(i, t)| (t.uid, i)).collect();
    let parents = p.parents();
    // the last leaf of each summary, worked out once
    let mut last_leaf: Vec<Option<usize>> = vec![None; n];
    for i in (0..n).rev() {
        if tasks[i].summary {
            let end = p.subtree_end(i);
            last_leaf[i] = (i + 1..end).rev().find(|&q| !tasks[q].summary);
        }
    }
    let mut preds: Vec<Vec<(usize, LinkType)>> = vec![vec![]; n];
    for &i in &leaves {
        let mut j = Some(i);
        while let Some(k) = j {
            for l in &tasks[k].preds {
                if let Some(&pi) = idx.get(&l.pred) {
                    if tasks[pi].summary {
                        if let Some(last) = last_leaf[pi] {
                            preds[i].push((last, l.kind));
                        }
                    } else {
                        preds[i].push((pi, l.kind));
                    }
                }
            }
            j = parents[k];
        }
    }
    // column = longest chain of predecessors, in topological order; tasks in or after a loop
    // get one more pass in outline order
    let mut succs: Vec<Vec<usize>> = vec![vec![]; n];
    let mut waiting: Vec<usize> = vec![0; n];
    for &i in &leaves {
        for &(pi, _) in &preds[i] {
            succs[pi].push(i);
            waiting[i] += 1;
        }
    }
    let mut depth: Vec<usize> = vec![0; n];
    let mut placed = vec![false; n];
    let mut queue: VecDeque<usize> = leaves.iter().copied().filter(|&i| waiting[i] == 0).collect();
    while let Some(i) = queue.pop_front() {
        placed[i] = true;
        for &s in &succs[i] {
            depth[s] = depth[s].max(depth[i] + 1);
            waiting[s] -= 1;
            if waiting[s] == 0 {
                queue.push_back(s);
            }
        }
    }
    for &i in &leaves {
        if !placed[i] {
            depth[i] = preds[i].iter().map(|&(q, _)| depth[q] + 1).max().unwrap_or(depth[i]);
        }
    }
    NetLayout { leaves, preds, depth }
}

/// `net_layout`, worked out again only when the outline or the links have changed.
fn net_layout_cached(ctx: &Context, p: &Project) -> Arc<NetLayout> {
    let id = Id::new("net_layout_cache");
    let key = net_key(p);
    if let Some((k, l)) = ctx.data_mut(|d| d.get_temp::<(u64, Arc<NetLayout>)>(id)) {
        if k == key {
            return l;
        }
    }
    let l = Arc::new(net_layout(p));
    ctx.data_mut(|d| d.insert_temp(id, (key, l.clone())));
    l
}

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
            for a in &t.assignments {
                if let Some(r) = self.proj.res_by_uid(a.res) {
                    let e = m.entry(a.res).or_default();
                    let h = a.work as f64 / 60.0;
                    match r.kind {
                        ResKind::Work => {
                            e.0 += h;
                            e.1 += r.rate * h + r.cost_per_use;
                        }
                        ResKind::Material => e.1 += r.rate * a.units + r.cost_per_use,
                        ResKind::Cost => e.1 += r.rate + r.cost_per_use,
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
            self.proj.ensure_resource_calendar(uid);
            self.res_sel = Some(self.proj.resources.len() - 1);
            self.dirty = true;
            return true;
        }
        let num = |s: &str| -> Option<f64> {
            let cleaned: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',' || *c == '-').collect();
            cleaned.replace(',', "").parse::<f64>().ok()
        };
        // a resource needs a name: refuse before taking an undo step
        if col == 1 && text.is_empty() {
            return false;
        }
        self.checkpoint();
        let r = &mut self.proj.resources[row];
        match col {
            1 => {
                // the resource's own calendar carries its name, as in Project
                let old = std::mem::replace(&mut r.name, text.into());
                if let Some(c) = r.calendar.and_then(|c| self.proj.calendars.iter_mut().find(|x| x.uid == c)) {
                    if c.name == old {
                        c.name = text.into();
                    }
                }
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
        let strip = Rect::from_min_max(full.min, pos2(full.left() + 6.0, full.bottom()));
        draw_view_strip(ui, strip, View::Resources.label());
        let area = Rect::from_min_max(pos2(strip.right(), full.top()), pos2(full.right() - 12.0, full.bottom()));
        let p = ui.painter_at(area);
        let header = Rect::from_min_size(area.min, vec2(area.width(), HEADER_H));
        p.rect_filled(header.expand2(vec2(20.0, 0.0)), 0.0, th().sunken);
        let body = Rect::from_min_max(pos2(area.left(), header.bottom()), area.max);
        let bp = ui.painter_at(body);
        let usage = self.res_usage();
        let n = self.proj.resources.len();
        let mut xs = vec![];
        let mut x = area.left();
        for (t, w) in RES_COLS {
            xs.push((x, w));
            let hp = p.with_clip_rect(Rect::from_min_size(pos2(x, header.top()), vec2(w, header.height())));
            if x > area.left() + 1.0 && w > 40.0 {
                let g = crate::modern::trunc(&hp, t, crate::modern::md(12.5), th().ink2, w - 12.0);
                if RES_COLS.iter().position(|c| c.0 == t).unwrap_or(0) >= 5 {
                    hp.galley(pos2(x + w - 8.0 - g.size().x, header.center().y - g.size().y / 2.0), g, th().ink2);
                } else {
                    hp.galley(pos2(x + 8.0, header.center().y - g.size().y / 2.0), g, th().ink2);
                }
            }
            p.line_segment([pos2(x + w, area.top() + 12.0), pos2(x + w, header.bottom() - 12.0)], Stroke::new(1.0, th().line));
            x += w;
        }
        p.line_segment([pos2(area.left(), header.bottom()), pos2(area.right(), header.bottom())], Stroke::new(1.0, th().line));
        bp.rect_filled(Rect::from_min_max(pos2(xs[0].0, body.top()), pos2(xs[0].0 + xs[0].1, body.bottom())), 0.0, th().surface);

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
                    bp.rect_filled(Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), ROW_H)), 0.0, th().accent_soft);
                    bp.rect_filled(Rect::from_min_size(pos2(area.left(), y), vec2(3.0, ROW_H)), 0.0, th().accent);
                }
                for (c, &(cx, cw)) in xs.iter().enumerate() {
                    let cell = Rect::from_min_size(pos2(cx, y), vec2(cw, ROW_H));
                    let cp = bp.with_clip_rect(cell.intersect(body));
                    if c == 0 {
                        if r.overallocated {
                            crate::icons::draw(&cp, crate::icons::Icon::Alert, cell.center(), 13.0, th().danger);
                        }
                        continue;
                    }
                    let s = self.res_cell_text(k, c, &usage);
                    let col = if r.overallocated && c == 1 { th().danger } else { th().ink };
                    if c >= 5 {
                        cp.text(pos2(cell.right() - 8.0, cell.center().y), Align2::RIGHT_CENTER, s, crate::modern::rg(13.5), if c == 1 { col } else { th().ink });
                    } else if c == 1 {
                        crate::modern::avatar(&cp, pos2(cell.left() + 19.0, cell.center().y), 10.0, &r.name);
                        let font = if r.overallocated { crate::modern::sb(13.5) } else { crate::modern::md(13.5) };
                        cp.text(pos2(cell.left() + 36.0, cell.center().y), Align2::LEFT_CENTER, s, font, col);
                    } else if c == 2 {
                        let g = cp.layout_no_wrap(s, crate::modern::md(11.5), th().ink2);
                        let pr = Rect::from_min_size(pos2(cell.left() + 8.0, cell.center().y - 10.0), vec2(g.size().x + 14.0, 20.0));
                        cp.rect_filled(pr, 6.0, th().chip);
                        cp.galley(pos2(pr.left() + 7.0, pr.center().y - g.size().y / 2.0), g, th().ink2);
                    } else {
                        cp.text(pos2(cell.left() + 8.0, cell.center().y), Align2::LEFT_CENTER, s, crate::modern::rg(13.5), if c == 3 { th().ink2 } else { th().ink });
                    }
                }
            }
            bp.line_segment([pos2(area.left(), y + ROW_H), pos2(area.right(), y + ROW_H)], Stroke::new(1.0, th().line));
        }
        if n == 0 {
            bp.text(
                pos2(xs[1].0 + 5.0, body.top() + ROW_H * 2.5),
                Align2::LEFT_CENTER,
                "Click the first row to type a resource name (people, equipment or materials).",
                FontId::proportional(12.5),
                th().ink2,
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
            ui.painter().rect_filled(cell, 0.0, th().surface);
            ui.painter().rect_stroke(cell, 0.0, Stroke::new(1.5, th().accent), StrokeKind::Inside);
            let id = Id::new("plandeck_res_edit");
            let r = ui.put(
                cell.shrink(1.5),
                TextEdit::singleline(&mut e.text).id(id).frame(Frame::NONE).font(FontId::proportional(13.0)).margin(vec2(4.0, 0.0)).vertical_align(Align::Center),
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
        let strip = Rect::from_min_max(full.min, pos2(full.left() + 6.0, full.bottom()));
        draw_view_strip(ui, strip, View::Network.label());
        let area = Rect::from_min_max(pos2(strip.right(), full.top()), full.max);
        let p = ui.painter_at(area);
        p.rect_filled(area, 0.0, th().sunken);
        {
            // dot grid that moves with the diagram
            let step = 24.0;
            let ox = (self.net_offset.x).rem_euclid(step);
            let oy = (self.net_offset.y).rem_euclid(step);
            let mut y = area.top() + oy;
            let dot = th().line_strong;
            while y < area.bottom() {
                let mut x = area.left() + ox;
                while x < area.right() {
                    p.circle_filled(pos2(x, y), 1.0, dot);
                    x += step;
                }
                y += step;
            }
        }
        let phases = self.phase_colors();

        let tasks = &self.proj.tasks;
        let n = tasks.len();
        let layout = net_layout_cached(ui.ctx(), &self.proj);
        let (leaves, preds, depth) = (&layout.leaves, &layout.preds, &layout.depth);
        let (bw, bh, gx, gy) = (236.0, 96.0, 56.0, 22.0);
        let mut slot: HashMap<usize, usize> = HashMap::new();
        let mut pos: Vec<Pos2> = vec![Pos2::ZERO; n];
        for &i in leaves {
            let d = depth[i];
            let s = slot.entry(d).or_insert(0);
            pos[i] = pos2(area.left() + self.net_offset.x + d as f32 * (bw + gx), area.top() + self.net_offset.y + *s as f32 * (bh + gy));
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
        for &i in leaves {
            for &(pi, _) in &preds[i] {
                let (a, b) = (pos[pi], pos[i]);
                let from = pos2(a.x + bw, a.y + bh / 2.0);
                let to = pos2(b.x, b.y + bh / 2.0);
                let midx = from.x + gx / 2.0;
                // only the arrows that cross the view (with the bend, and the arrowhead
                // reaching 7 back and 4 up and down)
                if !Rect::from_two_pos(from, to).union(Rect::from_two_pos(pos2(midx, from.y), to)).expand(8.0).intersects(area) {
                    continue;
                }
                let col = if crit_on && tasks[pi].critical && tasks[i].critical { th().danger } else { th().link };
                p.add(Shape::line(vec![from, pos2(midx, from.y), pos2(midx, to.y), pos2(to.x - 1.0, to.y)], Stroke::new(1.5, col)));
                p.add(Shape::convex_polygon(vec![to, pos2(to.x - 7.0, to.y - 4.0), pos2(to.x - 7.0, to.y + 4.0)], col, Stroke::NONE));
            }
        }
        let mut clicked = None;
        let mut dbl = None;
        let pointer = resp.interact_pointer_pos();
        for &i in leaves {
            let t = &tasks[i];
            let o = pos[i];
            let r = Rect::from_min_size(o, vec2(bw, bh));
            if !r.intersects(area) {
                continue;
            }
            let selected = self.sel.contains(&i);
            let stripe = if t.critical { th().danger } else if t.percent >= 100 { th().success } else { phases[i] };
            crate::modern::shadow(&p, r, 10.0, 8, 2);
            p.rect_filled(r, 10.0, if selected { th().accent_soft } else { th().surface });
            p.rect_stroke(r, 10.0, Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { th().accent } else if t.critical { mix(th().danger, th().surface, 0.4) } else { th().line }), StrokeKind::Inside);
            let cp = p.with_clip_rect(r.shrink(1.0));
            cp.rect_filled(Rect::from_min_size(r.min, vec2(4.0, bh)), CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 }, stripe);
            let g = crate::modern::trunc(&cp, &t.name, crate::modern::sb(13.0), th().ink, bw - 60.0);
            cp.galley(r.left_top() + vec2(14.0, 10.0), g, th().ink);
            cp.text(r.right_top() + vec2(-12.0, 18.0), Align2::RIGHT_CENTER, format!("#{}", i + 1), crate::modern::md(11.0), th().ink3);
            let small = crate::modern::rg(11.5);
            let lbl = crate::modern::md(10.5);
            let field = |x: f32, kw: f32, y: f32, k: &str, v: String| {
                cp.text(r.left_top() + vec2(x, y), Align2::LEFT_CENTER, k, lbl.clone(), th().ink3);
                let g = crate::modern::trunc(&cp, &v, small.clone(), th().ink, bw - x - kw - 12.0);
                crate::modern::put(&cp, r.left_top() + vec2(x + kw, y), g, th().ink);
            };
            field(14.0, 40.0, 40.0, "Start", t.start.format("%b %-d").to_string());
            field(116.0, 30.0, 40.0, "Dur", self.proj.fmt_dur(t.duration));
            field(14.0, 40.0, 58.0, "Finish", t.finish.format("%b %-d").to_string());
            let res = self.proj.resource_names(t);
            field(116.0, 30.0, 58.0, "Res", if res.is_empty() { "–".to_string() } else { res });
            let bar = Rect::from_min_size(pos2(r.left() + 14.0, r.bottom() - 16.0), vec2(bw - 64.0, 4.0));
            cp.rect_filled(bar, 2.0, th().chip);
            if t.percent > 0 {
                cp.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * t.percent as f32 / 100.0).max(4.0), 4.0)), 2.0, stripe);
            }
            cp.text(pos2(r.right() - 12.0, bar.center().y), Align2::RIGHT_CENTER, format!("{}%", t.percent), crate::modern::md(10.5), th().ink2);
            // Project's convention: X through finished boxes, / through started ones
            let mark = Stroke::new(1.0, stripe.gamma_multiply(0.35));
            if t.percent >= 100 {
                cp.line_segment([r.left_top() + vec2(6.0, 6.0), r.right_bottom() - vec2(6.0, 6.0)], mark);
                cp.line_segment([pos2(r.right() - 6.0, r.top() + 6.0), pos2(r.left() + 6.0, r.bottom() - 6.0)], mark);
            } else if t.percent > 0 {
                cp.line_segment([pos2(r.left() + 6.0, r.bottom() - 6.0), pos2(r.right() - 6.0, r.top() + 6.0)], mark);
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
            p.text(area.center(), Align2::CENTER_CENTER, "No tasks yet – add tasks in the Gantt Chart view.", FontId::proportional(14.0), th().ink2);
        }
        {
            let txt = "Drag to pan  ·  X = complete, / = in progress";
            let g = p.layout_no_wrap(txt.to_string(), crate::modern::rg(11.5), th().ink2);
            let r = Rect::from_min_size(area.right_bottom() - g.size() - vec2(32.0, 26.0), g.size() + vec2(20.0, 12.0));
            p.rect(r, 8.0, th().surface, Stroke::new(1.0, th().line), StrokeKind::Inside);
            p.galley(r.min + vec2(10.0, 6.0), g, th().ink2);
        }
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
        let strip = Rect::from_min_max(full.min, pos2(full.left() + 6.0, full.bottom()));
        draw_view_strip(ui, strip, View::Calendar.label());
        let area = Rect::from_min_max(pos2(strip.right() + 8.0, full.top() + 6.0), full.max - vec2(8.0, 6.0));
        let month = NaiveDate::from_ymd_opt(self.cal_month.year(), self.cal_month.month(), 1).unwrap();
        let grid = Rect::from_min_max(pos2(area.left() - 8.0, area.top() - 6.0), area.max + vec2(8.0, 6.0));
        let p = ui.painter_at(grid);
        let day_h = 34.0;
        let phases = self.phase_colors();
        let filtering = self.filtering();
        let cw = grid.width() / 7.0;
        for (k, dn) in ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].iter().enumerate() {
            let r = Rect::from_min_size(pos2(grid.left() + k as f32 * cw, grid.top()), vec2(cw, day_h));
            p.rect_filled(r, 0.0, th().sunken);
            let label = if cw > 110.0 { dn.to_string() } else { dn[..3].to_string() };
            p.text(r.center(), Align2::CENTER_CENTER, label, crate::modern::md(12.0), th().ink2);
        }
        let first = week_start(month);
        let next_month = NaiveDate::from_ymd_opt(if month.month() == 12 { month.year() + 1 } else { month.year() }, if month.month() == 12 { 1 } else { month.month() + 1 }, 1).unwrap();
        let weeks = (((next_month - first).num_days() + 6) / 7) as usize;
        let wh = (grid.height() - day_h) / weeks as f32;
        let cal = self.proj.calendar();
        let tasks: Vec<usize> = (0..self.proj.tasks.len()).filter(|&i| !self.proj.tasks[i].summary && (!filtering || self.task_matches(i)) && !self.done_hidden(i)).collect();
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
                    th().sunken
                } else if !cal.is_work_day(day) {
                    th().weekend
                } else {
                    th().surface
                };
                p.rect_filled(r, 0.0, fill);
                p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, th().line));
                if d > 0 {
                    p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, th().line));
                }
                let nc = pos2(r.left() + 16.0, r.top() + 14.0);
                let label = if day.day() == 1 { day.format("%b %-d").to_string() } else { day.format("%-d").to_string() };
                if day == self.today {
                    let g = p.layout_no_wrap(label, crate::modern::sb(11.5), th().on_accent);
                    let pr = Rect::from_center_size(pos2(nc.x - 6.0 + (g.size().x + 12.0).max(22.0) / 2.0, nc.y), vec2((g.size().x + 12.0).max(22.0), 22.0));
                    p.rect_filled(pr, 11.0, th().accent);
                    p.galley(pr.center() - g.size() / 2.0, g, th().on_accent);
                } else {
                    let col = if in_month { th().ink } else { th().ink3 };
                    p.text(pos2(nc.x - 5.0, nc.y), Align2::LEFT_CENTER, label, crate::modern::md(12.0), col);
                }
            }
            // tasks overlapping this week, assigned to lanes
            let mut lanes: Vec<i64> = vec![];
            let lane_h = 22.0;
            let max_lanes = ((wh - 34.0) / lane_h).floor().max(0.0) as usize;
            let mut hidden = [0usize; 7];
            for &i in &tasks {
                let t = &self.proj.tasks[i];
                let s = t.start.date();
                let f = crate::report::finish_day(t.start, t.finish);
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
                let y = top + 28.0 + lane as f32 * lane_h;
                let x0 = grid.left() + a as f32 * cw + 3.0;
                let x1 = grid.left() + (b + 1) as f32 * cw - 3.0;
                let r = Rect::from_min_max(pos2(x0, y), pos2(x1, y + lane_h - 3.0));
                let selected = self.sel.contains(&i);
                let pc = if self.show_critical && t.critical { th().danger } else { phases[i] };
                if t.is_milestone() {
                    diamond(&p, pos2(x0 + 7.0, r.center().y), 5.5, pc);
                    let cp = p.with_clip_rect(r);
                    cp.text(pos2(x0 + 17.0, r.center().y), Align2::LEFT_CENTER, &t.name, crate::modern::sb(11.5), th().ink);
                } else {
                    let starts_here = s >= ws;
                    let ends_here = f < we;
                    let rad = CornerRadius { nw: if starts_here { 6 } else { 0 }, sw: if starts_here { 6 } else { 0 }, ne: if ends_here { 6 } else { 0 }, se: if ends_here { 6 } else { 0 } };
                    p.rect_filled(r, rad, mix(th().surface, pc, if th().dark { 0.3 } else { 0.16 }));
                    if starts_here {
                        p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, pc);
                    }
                    if selected {
                        p.rect_stroke(r, rad, Stroke::new(1.5, th().accent), StrokeKind::Inside);
                    }
                    let cp = p.with_clip_rect(r.shrink(2.0));
                    let ink = if th().dark { mix(pc, Color32::WHITE, 0.55) } else { mix(pc, Color32::BLACK, 0.45) };
                    let done = t.percent >= 100;
                    cp.text(pos2(r.left() + 9.0, r.center().y), Align2::LEFT_CENTER, &t.name, crate::modern::md(11.5), if done { th().ink3 } else { ink });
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
                        crate::modern::md(11.0),
                        th().ink2,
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn plan(names: &[(&str, u32)]) -> Project {
        let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 1, 5).unwrap());
        for &(name, level) in names {
            let uid = p.alloc_uid();
            let mut t = Task::new(uid, name, DAY_MIN);
            t.level = level;
            p.tasks.push(t);
        }
        p.schedule();
        p
    }

    fn link(p: &mut Project, from: usize, to: usize) {
        let pred = p.tasks[from].uid;
        p.tasks[to].preds.push(crate::model::Link { pred, kind: LinkType::FS, lag: 0 });
    }

    #[test]
    fn network_columns_follow_the_longest_chain() {
        // A → B → D, A → D, C alone; a phase "P" holding E and F, and G after the phase
        let mut p = plan(&[("A", 1), ("B", 1), ("C", 1), ("D", 1), ("P", 1), ("E", 2), ("F", 2), ("G", 1)]);
        p.tasks[4].summary = true;
        link(&mut p, 0, 1);
        link(&mut p, 1, 3);
        link(&mut p, 0, 3);
        link(&mut p, 3, 5);
        link(&mut p, 4, 7);
        let l = net_layout(&p);
        assert_eq!(l.leaves, vec![0, 1, 2, 3, 5, 6, 7]);
        assert_eq!((l.depth[0], l.depth[1], l.depth[2], l.depth[3]), (0, 1, 0, 2));
        // E after D; F inherits nothing; G comes after the phase's last leaf F
        assert_eq!((l.depth[5], l.depth[6], l.depth[7]), (3, 0, 1));
        assert_eq!(l.preds[7], vec![(6, LinkType::FS)]);
    }

    #[test]
    fn an_empty_resource_name_takes_no_undo_step() {
        let mut p = plan(&[("A", 1)]);
        let u = p.alloc_res_uid();
        p.resources.push(Resource::new(u, "Ann"));
        let mut app = crate::chart::test_app(p);
        app.checkpoint();
        app.undo.clear();
        app.redo.push(app.proj.clone());
        assert!(!app.commit_res_edit(0, 1, "  "));
        assert_eq!((app.undo.len(), app.redo.len()), (0, 1));
        assert_eq!(app.proj.resources[0].name, "Ann");
    }

    #[test]
    fn network_layout_survives_a_loop() {
        let mut p = plan(&[("A", 1), ("B", 1), ("C", 1)]);
        link(&mut p, 0, 1);
        link(&mut p, 1, 2);
        link(&mut p, 2, 1);
        let l = net_layout(&p);
        assert_eq!(l.depth[0], 0);
        assert!(l.depth[1] >= 1 && l.depth[2] >= 1);
    }
}
