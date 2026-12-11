//! Task table (left side of the Gantt chart, and the Task Sheet view).

use crate::{app::*, icons::{draw as icon, Icon}, model::*, modern::{md, put, sb, trunc}};
use egui::*;

pub fn diamond(p: &Painter, c: Pos2, r: f32, fill: Color32) {
    p.add(Shape::convex_polygon(vec![pos2(c.x, c.y - r), pos2(c.x + r, c.y), pos2(c.x, c.y + r), pos2(c.x - r, c.y)], fill, Stroke::NONE));
}

/// Simple scrollbar; returns the new offset.
pub fn scrollbar(ui: &mut Ui, rect: Rect, vertical: bool, offset: f32, content: f32, view: f32, id: &str) -> f32 {
    let p = ui.painter_at(rect);
    if !(content.is_finite() && view.is_finite()) || content <= view + 0.5 { return 0.0; }
    let (max_off, offset, track) = (content - view, if offset.is_finite() { offset } else { 0.0 }, if vertical { rect.height() } else { rect.width() });
    if track.is_nan() || track < 8.0 { return offset.clamp(0.0, max_off); }
    let thumb = (view / content * track).max(24.0).min(track);
    let pos = offset / max_off * (track - thumb);
    let mut tr = if vertical { Rect::from_min_size(pos2(rect.right() - 8.0, rect.top() + pos + 2.0), vec2(5.0, thumb - 4.0)) }
        else { Rect::from_min_size(pos2(rect.left() + pos + 2.0, rect.bottom() - 8.0), vec2(thumb - 4.0, 5.0)) };
    let resp = ui.interact(rect, ui.id().with(id), Sense::click_and_drag());
    let hot = resp.dragged() || resp.hovered();
    if hot { tr = tr.expand2(if vertical { vec2(1.0, 0.0) } else { vec2(0.0, 1.0) }); }
    p.rect_filled(tr, 3.0, if hot { th().ink3 } else { th().line_strong });
    let (mut off, span) = (offset, (track - thumb).max(1.0));
    if resp.dragged() { off += if vertical { resp.drag_delta().y } else { resp.drag_delta().x } / span * max_off; }
    else if resp.clicked() { if let Some(pp) = resp.interact_pointer_pos() { off = ((if vertical { pp.y - rect.top() } else { pp.x - rect.left() }) - thumb / 2.0) / span * max_off; } }
    off.clamp(0.0, max_off)
}

fn pinch_step(acc: f32, zoom: usize) -> (i32, f32) {
    let (top, zoom) = (ZOOMS.len() - 1, zoom.min(ZOOMS.len() - 1));
    if !acc.is_finite() || acc <= 0.0 { return (0, 1.0); }
    if zoom < top && acc >= ZOOMS[zoom + 1] / ZOOMS[zoom] { return (1, acc * ZOOMS[zoom] / ZOOMS[zoom + 1]); }
    if zoom > 0 && acc <= ZOOMS[zoom - 1] / ZOOMS[zoom] { return (-1, acc * ZOOMS[zoom] / ZOOMS[zoom - 1]); }
    (0, if zoom == top { acc.min(1.0) } else if zoom == 0 { acc.max(1.0) } else { acc })
}

impl PlanApp {
    pub fn selected_rows(&self) -> Vec<bool> {
        let mut out = vec![false; self.proj.tasks.len()];
        for &i in &self.sel { if let Some(x) = out.get_mut(i) { *x = true; } }
        out
    }

    pub fn toggle_collapsed(&mut self, i: usize) {
        let Some(t) = self.proj.tasks.get_mut(i) else { return };
        t.collapsed = !t.collapsed; if !t.collapsed { return; }
        let (end, before) = (self.proj.subtree_end(i), self.sel.len());
        let hidden = |k: usize| k > i && k < end;
        self.sel.retain(|&k| !hidden(k));
        if self.sel.len() != before && !self.sel.contains(&i) { self.sel.push(i); }
        if self.anchor.is_some_and(hidden) { self.anchor = Some(i); }
        if self.edit.as_ref().is_some_and(|e| hidden(e.row)) { self.edit = None; }
    }

    pub fn task_columns(&self) -> Vec<Col> {
        use Col::*;
        let mut v = vec![Id, Info];
        if self.view == View::TaskSheet { v.push(Mode); }
        if self.show_wbs { v.push(Wbs); }
        match self.view {
            View::Tracking => { v.extend([Name, Pct]); v.extend(self.custom_cols()); v.extend_from_slice(&[Duration, Start, Finish, BStart, BFinish]); }
            View::TaskSheet => { v.extend_from_slice(&[Name, Duration, Start, Finish, Pct, Pred, Res, Work, Cost, Slack, BStart, BFinish]); v.extend(self.custom_cols()); }
            _ => {
                v.extend_from_slice(&[Name, Duration, Start, Finish]);
                if !self.proj.custom_fields.is_empty() { v.push(Pct); v.extend(self.custom_cols()); }
                v.extend([Pred, Res]);
            }
        }
        if !self.table_order.is_empty() {
            let (mut out, mut rest): (Vec<_>, Vec<_>) = v.into_iter().partition(|c| !c.movable());
            rest.sort_by_key(|c| self.table_order.iter().position(|x| x == c).unwrap_or(usize::MAX));
            out.extend(rest); return out;
        }
        v
    }

    pub fn task_view(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap(); ui.allocate_rect(full, Sense::hover());
        let (area, sheet_only, sb, cols) = (Rect::from_min_max(pos2(full.left() + 6.0, full.top()), full.max), self.view == View::TaskSheet, 12.0, self.task_columns());
        let (total_cols, (table_rect, gantt_rect, split_rect)) = (cols.iter().map(|c| self.col_width(*c)).sum::<f32>(), if sheet_only {
            (Rect::from_min_max(area.min, pos2(area.right() - sb, area.bottom() - sb)), Rect::NOTHING, Rect::NOTHING)
        } else {
            let tw = self.table_w.clamp(120.0, (if self.compact { area.width() * 0.42 } else { area.width() - 160.0 }).max(120.0));
            let t = Rect::from_min_max(area.min, pos2(area.left() + tw, area.bottom() - sb));
            let s = Rect::from_min_max(pos2(t.right(), area.top()), pos2(t.right() + 5.0, area.bottom()));
            (t, Rect::from_min_max(pos2(s.right(), area.top()), pos2(area.right() - sb, area.bottom() - sb)), s)
        });
        if !sheet_only { self.gantt_w = gantt_rect.width().max(100.0); }

        let (vis, body_h, ctx, origin, origin_id) = (self.visible_rows(), (area.height() - HEADER_H - sb).max(10.0), ui.ctx().clone(), self.origin(), Id::new("gantt_origin"));
        let content_h = (vis.len() as f32 + 2.0) * ROW_H;
        if let Some((o, sx)) = ctx.data(|d| d.get_temp::<(chrono::NaiveDateTime, f32)>(origin_id)) {
            if o != origin && sx == self.scroll_x { self.scroll_x += (o - origin).num_minutes() as f32 / 1440.0 * self.ppd(); }
        }
        if let Some(hp) = ctx.pointer_hover_pos().filter(|&hp| area.contains(hp) && self.dialog.is_none() && self.palette.is_none()) {
            let ((d, zoom, shift), over_gantt) = (ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.shift)), gantt_rect.contains(hp));
            if zoom != 1.0 && over_gantt {
                let (pid, now) = (Id::new("gantt_pinch"), ctx.input(|i| i.time));
                let (acc, last) = ctx.data(|d| d.get_temp::<(f32, f64)>(pid)).unwrap_or((1.0, now));
                let (step, acc) = pinch_step((if now - last > 0.5 { 1.0 } else { acc }) * zoom, self.zoom);
                if step != 0 { self.zoom_keep_center(step); }
                ctx.data_mut(|d| d.insert_temp(pid, (acc, now)));
            } else if shift && over_gantt { self.scroll_x -= d.y + d.x; }
            else { self.scroll_y -= d.y; if over_gantt { self.scroll_x -= d.x; } }
        }
        if let Some(y) = self.pending_scroll_to.take().and_then(|r| vis.iter().position(|&v| v == r)).map(|k| k as f32 * ROW_H) {
            if y < self.scroll_y { self.scroll_y = y; } else if y + ROW_H > self.scroll_y + body_h { self.scroll_y = y + ROW_H - body_h; }
        }
        self.scroll_y = self.scroll_y.clamp(0.0, (content_h - body_h).max(0.0));
        let span_x = ((self.proj.finish_date().max(self.today.and_hms_opt(0, 0, 0).unwrap_or_default()) - origin).num_minutes() as f32 / 1440.0 + 60.0) * self.ppd();
        self.scroll_x = self.scroll_x.clamp(0.0, if sheet_only { f32::INFINITY } else { (span_x - gantt_rect.width()).max(0.0) });

        self.draw_table(ui, table_rect, &cols, &vis);
        let th = th();
        ui.painter().rect_filled(Rect::from_min_max(pos2(table_rect.left(), table_rect.bottom()), pos2(table_rect.right(), area.bottom())), 0.0, th.sunken);
        if !sheet_only {
            let resp = ui.interact(split_rect, ui.id().with("splitter"), Sense::drag());
            let (active, cx) = (resp.hovered() || resp.dragged(), split_rect.center().x);
            ui.painter().rect_filled(split_rect, 0.0, th.surface);
            ui.painter().line_segment([pos2(cx, split_rect.top()), pos2(cx, split_rect.bottom())], Stroke::new(if active { 2.0 } else { 1.0 }, if active { th.accent } else { th.line_strong }));
            if active { ui.painter().rect_filled(Rect::from_center_size(pos2(cx, split_rect.top() + HEADER_H / 2.0), vec2(5.0, 22.0)), 2.5, th.accent); ctx.set_cursor_icon(CursorIcon::ResizeHorizontal); }
            if resp.dragged() { self.table_w = (self.table_w + resp.drag_delta().x).clamp(120.0, total_cols + 40.0); }
            self.draw_gantt(ui, gantt_rect, &vis);
            let hr = Rect::from_min_max(pos2(gantt_rect.left(), gantt_rect.bottom()), pos2(gantt_rect.right(), area.bottom()));
            self.scroll_x = scrollbar(ui, hr, false, self.scroll_x, span_x, gantt_rect.width(), "hscroll");
        }
        self.scroll_y = scrollbar(ui, Rect::from_min_max(pos2(area.right() - sb, area.top() + HEADER_H), pos2(area.right(), area.bottom() - sb)), true, self.scroll_y, content_h, body_h, "vscroll");
        ui.painter().rect_filled(Rect::from_min_max(pos2(area.right() - sb, area.top()), pos2(area.right(), area.top() + HEADER_H)), 0.0, th.surface);
        ctx.data_mut(|d| d.insert_temp(origin_id, (origin, self.scroll_x)));
    }

    fn draw_table(&mut self, ui: &mut Ui, rect: Rect, cols: &[Col], vis: &[usize]) {
        let (th, painter, header) = (th(), ui.painter_at(rect), Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H)));
        let line = Stroke::new(1.0, th.line);
        painter.rect_filled(rect, 0.0, th.surface); painter.rect_filled(header, 0.0, th.sunken);
        let (n, mut x) = (self.proj.tasks.len(), rect.left());
        let col_x: Vec<(Col, f32, f32)> = cols.iter().map(|&c| { let w = self.col_width(c); let r = (c, x, w); x += w; r }).collect();
        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        let bp = ui.painter_at(body);
        if let Some(&(_, ix, iw)) = col_x.iter().find(|c| c.0 == Col::Id) { bp.rect_filled(Rect::from_min_max(pos2(ix, body.top()), pos2(ix + iw, body.bottom())), 0.0, th.surface); }

        let (first, count, picked) = ((self.scroll_y / ROW_H).floor().max(0.0) as usize, (body.height() / ROW_H).ceil() as usize + 2, self.selected_rows());
        let (wbs, roll) = (if self.show_wbs { self.proj.wbs_numbers() } else { vec![] }, if cols.contains(&Col::Cost) || cols.contains(&Col::Work) { self.proj.rollup_cost_work() } else { vec![] });
        for k in first..(first + count).min(vis.len() + 1) {
            let y = body.top() + k as f32 * ROW_H - self.scroll_y;
            if k < vis.len() {
                let (i, selected) = (vis[k], picked.get(vis[k]).copied().unwrap_or(false));
                if selected {
                    bp.rect_filled(Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), ROW_H)), 0.0, th.accent_soft);
                    bp.rect_filled(Rect::from_min_size(pos2(rect.left(), y), vec2(3.0, ROW_H)), 0.0, th.accent);
                }
                for &(c, cx, cw) in &col_x {
                    let cell = Rect::from_min_size(pos2(cx, y), vec2(cw, ROW_H));
                    if c == Col::Id && selected { bp.rect_filled(cell, 0.0, th.accent_soft); }
                    self.draw_cell(ui, &bp, cell, i, c, &wbs, &roll);
                }
            }
            bp.line_segment([pos2(rect.left(), y + ROW_H), pos2(rect.right(), y + ROW_H)], line);
        }
        for &(c, cx, cw) in &col_x {
            painter.line_segment([pos2(cx + cw, rect.top() + 10.0), pos2(cx + cw, rect.top() + HEADER_H - 10.0)], line);
            let hr = Rect::from_min_size(pos2(cx, rect.top()), vec2(cw, HEADER_H));
            let hp = painter.with_clip_rect(hr.intersect(rect));
            if c == Col::Info { icon(&hp, Icon::Info, hr.center(), 13.0, th.ink3); }
            else { let g = trunc(&hp, &self.col_title(c), md(12.5), th.ink2, cw - 10.0); hp.galley(pos2(hr.left() + 6.0, hr.center().y - g.size().y / 2.0), g, th.ink2); }
            let handle = Rect::from_min_max(pos2(cx + cw - 3.0, rect.top()), pos2(cx + cw + 3.0, rect.top() + HEADER_H));
            if handle.intersects(rect) {
                let r = ui.interact(handle, ui.id().with(("colresize", c)), Sense::drag());
                if r.hovered() || r.dragged() { ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal); }
                if r.dragged() { self.col_w.insert(c, (cw + r.drag_delta().x).max(22.0)); }
            }
            if c.movable() {
                let hb = Rect::from_min_max(pos2(cx + 4.0, rect.top()), pos2(cx + cw - 4.0, rect.top() + HEADER_H)).intersect(rect);
                if hb.width() >= 4.0 {
                    let mut r = ui.interact(hb, ui.id().with(("colmove", c)), Sense::drag());
                    if self.simple() && self.table_col_drag.is_none() && self.col_title(c) != c.title() && !matches!(c, Col::Custom(_)) { r = r.on_hover_text(format!("Called \"{}\" in Microsoft Project", c.title())); }
                    if r.hovered() && self.table_col_drag.is_none() { ui.ctx().set_cursor_icon(CursorIcon::Grab); }
                    if r.drag_started() { self.table_col_drag = Some(c); }
                }
            }
        }
        painter.line_segment([pos2(rect.left(), header.bottom()), pos2(rect.right(), header.bottom())], line);

        if let Some(dc) = self.table_col_drag {
            let ctx = ui.ctx().clone();
            let ((ptr, released, down), others) = (ctx.input(|i| (i.pointer.interact_pos(), i.pointer.any_released(), i.pointer.primary_down())), col_x.iter().copied().filter(|x| x.0.movable() && x.0 != dc).collect::<Vec<_>>());
            if let Some(pp) = ptr {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                let target = others.iter().filter(|x| x.1 + x.2 / 2.0 < pp.x).count();
                let gx = (if target == 0 { others.first().map(|x| x.1).unwrap_or(rect.left()) } else { others[target - 1].1 + others[target - 1].2 }).clamp(rect.left(), rect.right());
                let lp = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("table_col_drag")));
                lp.line_segment([pos2(gx, rect.top() + 4.0), pos2(gx, rect.bottom())], Stroke::new(2.0, th.accent));
                let g = lp.layout_no_wrap(self.col_title(dc), FontId::proportional(14.0), th.ink);
                let ghost = Rect::from_min_size(pos2(pp.x - 20.0, rect.top() + 6.0), vec2(g.size().x + 24.0, HEADER_H - 12.0));
                lp.rect_filled(ghost, 6.0, th.raised); lp.rect_stroke(ghost, 4.0, Stroke::new(1.5, th.accent), StrokeKind::Inside);
                lp.galley(pos2(ghost.left() + 12.0, ghost.center().y - g.size().y / 2.0), g, th.ink);
                ctx.request_repaint();
                if released || !down {
                    let mut order: Vec<Col> = others.iter().map(|x| x.0).collect(); order.insert(target.min(order.len()), dc);
                    let prev = std::mem::take(&mut self.table_order);
                    self.table_order = order.clone(); self.table_order.extend(prev.into_iter().filter(|c| !order.contains(c)));
                    (self.table_col_drag, self.prefs.table_order) = (None, self.table_order.clone()); self.save_prefs();
                }
            } else if released || !down { self.table_col_drag = None; }
        }

        let (resp, scroll_y, mods) = (ui.interact(body, ui.id().with("table_body"), Sense::click_and_drag()), self.scroll_y, ui.input(|i| i.modifiers));
        let locate = |pos: Pos2| -> (usize, Option<Col>, f32) {
            let hit = col_x.iter().find(|(_, cx, cw)| pos.x >= *cx && pos.x < cx + cw);
            (((pos.y - body.top() + scroll_y) / ROW_H).floor().max(0.0) as usize, hit.map(|c| c.0), hit.map(|c| pos.x - c.1).unwrap_or(0.0))
        };
        if let Some(pos) = (resp.clicked() || resp.secondary_clicked()).then(|| resp.interact_pointer_pos()).flatten() {
            let (k, c, local_x) = locate(pos);
            if k < vis.len() {
                let (i, t) = (vis[k], &self.proj.tasks[vis[k]]);
                let (tri_x, is_parent) = ((t.level as f32 - 1.0) * 16.0 + 4.0, i + 1 < n && self.proj.tasks[i + 1].level > t.level);
                if resp.secondary_clicked() { if !self.sel.contains(&i) { (self.sel, self.anchor) = (vec![i], Some(i)); } self.menu = Some((Menu::Row(i), pos)); }
                else if c == Some(Col::Name) && is_parent && local_x >= tri_x - 2.0 && local_x <= tri_x + 14.0 { self.toggle_collapsed(i); }
                else if mods.shift { let a = self.anchor.and_then(|a| vis.iter().position(|&v| v == a)).unwrap_or(k); self.sel = vis[a.min(k)..=a.max(k)].to_vec(); }
                else if mods.command { if let Some(p) = self.sel.iter().position(|&s| s == i) { self.sel.remove(p); } else { self.sel.push(i); } self.anchor = Some(i); }
                else { let already = self.sel == [i]; (self.sel, self.anchor) = (vec![i], Some(i)); if already { if let Some(c) = c.filter(|c| c.editable()) { self.start_edit(i, c); } } }
            } else if k == vis.len() && resp.clicked() { self.sel.clear(); self.start_edit(n, Col::Name); }
            else { self.sel.clear(); }
        }
        if let Some((k, c, _)) = resp.double_clicked().then(|| resp.interact_pointer_pos().map(locate)).flatten().filter(|x| x.0 < vis.len()) {
            match c { Some(c) if c.editable() => self.start_edit(vis[k], c), _ => { self.sel = vec![vis[k]]; self.actions.push(Action::TaskInfo); } }
        }
        if let (true, Some(pos), Some(a)) = (resp.dragged() && !mods.command && !vis.is_empty(), resp.interact_pointer_pos(), self.anchor) {
            let k = locate(pos).0.min(vis.len() - 1);
            if let Some(ak) = vis.iter().position(|&v| v == a) { self.sel = vis[ak.min(k)..=ak.max(k)].to_vec(); }
        }
        if let Some(e) = self.edit.clone().filter(|e| !e.resource) {
            let k = if e.row >= n { Some(vis.len()) } else { vis.iter().position(|&v| v == e.row) };
            let (Some(k), Some(&(_, cx, cw))) = (k, col_x.iter().find(|c| c.0 == e.col)) else { self.edit = None; return; };
            let mut cell = Rect::from_min_size(pos2(cx, body.top() + k as f32 * ROW_H - self.scroll_y), vec2(cw, ROW_H));
            if e.col == Col::Name && e.row < n { cell.min.x += (self.proj.tasks[e.row].level as f32 - 1.0) * 16.0 + 14.0; }
            self.run_cell_editor(ui, cell, e, CellLook::classic(13.0));
        }
    }

    /// Text box over a cell; commits the value when done and moves to the next cell.
    pub fn run_cell_editor(&mut self, ui: &mut Ui, mut cell: Rect, mut e: CellEdit, look: CellLook) {
        let (n, t, p, id) = (self.proj.tasks.len(), th(), ui.painter().clone(), Id::new("plandeck_cell_edit"));
        let (new_row, suffix, font) = (e.row >= n && e.col == Col::Name && !e.resource, if look.right && e.col == Col::Pct && !e.resource { "%" } else { "" }, FontId::proportional(look.font_size));
        let suffix_w = if suffix.is_empty() { 0.0 } else { (p.layout_no_wrap(suffix.into(), font.clone(), t.ink2).size().x - 3.0).max(0.0) };
        let (ml, mr) = (look.pad_left, look.pad_right + suffix_w);
        let need = p.layout_no_wrap(e.text.clone(), font.clone(), t.ink).size().x + ml + mr + 7.0;
        if need > cell.width() { let room = ui.clip_rect(); if look.right { cell.min.x = (cell.max.x - need).max(room.left()); } else { cell.max.x = (cell.min.x + need).min(room.right()); } }
        if look.radius > 0.0 { p.rect_stroke(cell.expand(1.0), look.radius + 1.0, Stroke::new(3.0, t.accent_soft), StrokeKind::Outside); }
        p.rect(cell, look.radius, t.surface, Stroke::new(1.5, t.accent), StrokeKind::Inside);
        let mut te = TextEdit::singleline(&mut e.text).id(id).font(font.clone()).text_color(t.ink).vertical_align(Align::Center)
            .frame(Frame::NONE.inner_margin(Margin { left: ml.round() as i8, right: mr.round() as i8, top: 0, bottom: 0 }))
            .horizontal_align(if look.right { Align::Max } else { Align::Min }).desired_width(cell.width() - 3.0 - ml - mr);
        if new_row { te = te.hint_text(if n == 0 { "Type your first task, then press Enter" } else { "Type a task – e.g. \"Bake cake 2 days after Buy flour @Sam\"" }); }
        let inner = cell.shrink(1.5); let r = ui.put(inner, te);
        if !suffix.is_empty() { ui.painter().text(pos2(inner.right() - look.pad_right, inner.center().y), Align2::RIGHT_CENTER, suffix, font, t.ink2); }
        if !e.focused {
            r.request_focus(); e.focused = true;
            if look.select_all && e.col != Col::Name {
                let mut st = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(e.text.chars().count()))));
                st.store(ui.ctx(), id);
            }
        }
        let (ctx, picked) = (ui.ctx().clone(), self.cell_helper(ui.ctx(), cell, &e));
        let has_pick = picked.is_some();
        if let Some(pick) = picked { e.text = match pick { crate::easy::CellPick::Date(d) => fmt_date_short(d), crate::easy::CellPick::Duration(m) => self.proj.fmt_dur(m) }; }
        let (enter, esc, tab, up, down) = if has_pick { (false, false, false, false, false) }
            else { ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape), i.key_pressed(Key::Tab), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown))) };
        if esc { self.edit = None; return; }
        if !has_pick && r.lost_focus() && self.pointer_on_cell_helper(&ctx) { e.focused = false; self.edit = Some(e); return; }
        if !has_pick && !(r.lost_focus() || (!e.resource && (up || down) && r.has_focus())) { self.edit = Some(e); return; }

        self.edit = None; ctx.data_mut(|d| d.remove::<Rect>(Id::new("cell_helper_rect"))); ui.memory_mut(|m| m.surrender_focus(id));
        let was_new = e.row >= if e.resource { self.proj.resources.len() } else { n };
        let ok = if e.resource { self.commit_res_edit(e.row, e.rcol as usize, &e.text) } else { self.commit_edit(&e) };
        if !ok { e.focused = false; self.edit = Some(e); return; }
        if e.resource {
            if was_new && enter && !e.text.trim().is_empty() { self.edit = Some(CellEdit { row: self.proj.resources.len(), col: Col::Name, text: String::new(), focused: false, resource: true, rcol: 1 }); }
            return;
        }
        if has_pick { return; }
        if was_new && enter { self.start_edit(self.proj.tasks.len(), Col::Name); }
        else if tab {
            let cols = self.task_columns();
            if let Some(next) = cols.iter().position(|c| *c == e.col).and_then(|p| cols[p + 1..].iter().find(|c| c.editable())) {
                let row = if was_new { self.proj.tasks.len().saturating_sub(1) } else { e.row };
                self.sel = vec![row]; self.start_edit(row, *next);
            }
        } else if !was_new && (enter || down || up) {
            let vis = self.visible_rows();
            if let Some(p) = vis.iter().position(|&v| v == e.row) {
                if enter || down { if let Some(&nx) = vis.get(p + 1) { (self.sel, self.anchor, self.pending_scroll_to) = (vec![nx], Some(nx), Some(nx)); } else { self.sel.clear(); } }
                else if p > 0 { let nx = vis[p - 1]; (self.sel, self.pending_scroll_to) = (vec![nx], Some(nx)); }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_cell(&self, ui: &Ui, bp: &Painter, cell: Rect, i: usize, c: Col, wbs: &[String], roll: &[(f64, f64)]) {
        let (th, p, t, n, font, lc) = (th(), bp.with_clip_rect(cell.intersect(bp.clip_rect())), &self.proj.tasks[i], self.proj.tasks.len(), FontId::proportional(14.0), pos2(cell.left() + 5.0, cell.center().y));
        let text_at = |pos: Pos2, s: &str, f: FontId, col: Color32| { put(&p, pos, trunc(&p, s, f, col, cell.right() - 2.0 - pos.x), col); };
        match c {
            Col::Id => { p.text(cell.center(), Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(12.0), th.ink2); }
            Col::Info => {
                let mut icons: Vec<(Icon, Color32, String)> = vec![];
                if let (true, Some(d)) = (t.deadline_missed(), t.deadline) { icons.push((Icon::Alert, th.danger, format!("This task finishes on {} after its deadline of {}.", fmt_datetime(t.finish), fmt_datetime(d)))); }
                if t.percent >= 100 && !t.summary { icons.push((Icon::Check, th.success, "This task is complete.".into())); }
                if !t.notes.is_empty() { icons.push((Icon::Note, th.ink3, format!("Notes: {}", t.notes))); }
                if t.overallocated { icons.push((Icon::Alert, th.danger, "A resource on this task has overlapping work (overallocated).".into())); }
                if !matches!(t.constraint_type, ConstraintType::Asap | ConstraintType::Alap) && !t.summary || t.summary && t.constraint.is_some() { icons.push((Icon::Calendar, th.ink3, format!("This task has a '{}' constraint on {}.", t.constraint_type.label(), t.constraint.map(fmt_datetime).unwrap_or_default()))); }
                if let Some(cal) = t.calendar.and_then(|c| self.proj.calendar_by_uid(c)) { icons.push((Icon::Calendar, th.ink3, format!("The calendar '{}' is assigned to the task.", cal.name))); }
                for (k, (ic, col, _)) in icons.iter().take(2).enumerate() { icon(&p, *ic, pos2(cell.left() + 9.0 + k as f32 * 14.0, cell.center().y), 12.0, *col); }
                if !icons.is_empty() && ui.rect_contains_pointer(cell) && ui.ctx().dragged_id().is_none() { egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), Id::new("infotip"), PopupAnchor::Pointer).show(|ui| { for (_, _, s) in &icons { ui.label(s); } }); }
            }
            Col::Mode => {
                let c0 = cell.center();
                if t.summary { p.rect_filled(Rect::from_center_size(c0, vec2(16.0, 5.0)), 0.0, th.summary); }
                else if t.mode == TaskMode::Manual { icon(&p, Icon::Flag, c0, 12.0, th.manual); }
                else { let (r, col) = (Rect::from_center_size(c0 - vec2(3.0, 0.0), vec2(12.0, 7.0)), deepen(th.accent)); p.rect_filled(r, 1.0, col); p.add(Shape::convex_polygon(vec![pos2(r.right() + 1.0, c0.y - 5.0), pos2(r.right() + 7.0, c0.y), pos2(r.right() + 1.0, c0.y + 5.0)], col, Stroke::NONE)); }
            }
            Col::Wbs => text_at(lc, wbs.get(i).map(String::as_str).unwrap_or(""), font, th.ink),
            Col::Name => {
                let indent = (t.level as f32 - 1.0) * 16.0;
                if i + 1 < n && self.proj.tasks[i + 1].level > t.level {
                    let (cx, cy) = (cell.left() + indent + 9.0, cell.center().y);
                    let pts = if t.collapsed { vec![pos2(cx - 3.0, cy - 5.0), pos2(cx + 3.0, cy), pos2(cx - 3.0, cy + 5.0)] } else { vec![pos2(cx - 5.0, cy - 3.0), pos2(cx + 5.0, cy - 3.0), pos2(cx, cy + 3.0)] };
                    p.add(Shape::convex_polygon(pts, th.ink3, Stroke::NONE));
                }
                text_at(pos2(cell.left() + indent + 18.0, cell.center().y), &t.name, if t.summary { sb(13.0) } else { font }, th.ink);
            }
            Col::Work => text_at(lc, &format!("{} hrs", fmt_num(roll.get(i).map(|r| r.1).unwrap_or(0.0))), font, th.ink),
            Col::Cost => { p.text(pos2(cell.right() - 8.0, cell.center().y), Align2::RIGHT_CENTER, money(roll.get(i).map(|r| r.0).unwrap_or(0.0), &self.proj.currency), font, th.ink); }
            _ => text_at(lc, &self.cell_text(i, c), if t.summary { sb(13.0) } else { font }, if c == Col::Slack && t.slack <= 0 && !t.summary { th.danger } else { th.ink }),
        }
    }
}

#[derive(Clone, Copy)]
pub struct CellLook { pub font_size: f32, pub radius: f32, pub pad_left: f32, pub pad_right: f32, pub right: bool, pub select_all: bool }
impl CellLook { pub fn classic(font_size: f32) -> Self { CellLook { font_size, radius: 0.0, pad_left: 4.0, pad_right: 4.0, right: false, select_all: false } } }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::{round_the_clock, test_app, test_app_in};
    fn frame(app: &mut PlanApp, ctx: &Context, size: Vec2) { ctx.run_ui(RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() }, |ui| app.task_view(ui)).textures_delta.clear(); }
    #[test] fn a_tiny_window_does_not_crash_the_task_views() {
        let ctx = Context::default(); let mut app = test_app_in(&ctx, round_the_clock(&[("A", 2), ("B", 3)]));
        for v in [View::Gantt, View::TaskSheet] { app.view = v; for h in [0.0, 30.0, 60.0, 79.0] { frame(&mut app, &ctx, vec2(400.0, h)); } }
        frame(&mut app, &ctx, vec2(0.0, 0.0));
    }
    #[test] fn the_scrollbar_takes_odd_sizes() {
        let ctx = Context::default();
        ctx.run_ui(RawInput::default(), |ui| {
            let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(12.0, 10.0));
            assert_eq!(scrollbar(ui, r, true, 50.0, 1000.0, 100.0, "a"), 50.0);
            assert_eq!(scrollbar(ui, r, true, 5000.0, 1000.0, 100.0, "b"), 900.0);
            assert_eq!(scrollbar(ui, r, true, 50.0, f32::NAN, 100.0, "c"), 0.0);
            assert_eq!(scrollbar(ui, r, true, f32::NAN, 1000.0, 100.0, "d"), 0.0);
            assert_eq!(scrollbar(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(12.0, 40.0)), true, 50.0, 1000.0, 100.0, "e"), 50.0);
        }).textures_delta.clear();
    }
    #[test] fn a_gentle_pinch_zooms_one_level_at_a_time() {
        let (mut zoom, mut acc, mut steps) = (6usize, 1.0f32, vec![]);
        for _ in 0..10 { let (s, a) = pinch_step(acc * 0.97, zoom); acc = a; if s != 0 { steps.push(s); zoom = (zoom as i32 + s) as usize; } }
        assert!(steps.is_empty(), "{steps:?}");
        for _ in 0..4 { let (s, a) = pinch_step(acc * 0.97, zoom); acc = a; if s != 0 { steps.push(s); zoom = (zoom as i32 + s) as usize; } }
        assert_eq!((steps, zoom), (vec![-1], 5));
        assert_eq!(pinch_step(10.0, 2).0, 1); assert_eq!(pinch_step(3.0, ZOOMS.len() - 1), (0, 1.0)); assert_eq!(pinch_step(0.1, 0), (0, 1.0));
    }
    #[test] fn closing_a_summary_selects_it_in_place_of_its_hidden_tasks() {
        let mut p = round_the_clock(&[("Phase", 0), ("A", 1), ("B", 1), ("After", 1)]);
        (p.tasks[1].level, p.tasks[2].level) = (2, 2); p.schedule();
        let mut app = test_app(p); (app.sel, app.anchor) = (vec![1, 2, 3], Some(2));
        app.toggle_collapsed(0); assert!(app.proj.tasks[0].collapsed);
        app.sel.sort(); assert_eq!(app.sel, vec![0, 3]); assert_eq!(app.anchor, Some(0));
        app.toggle_collapsed(0); assert_eq!(app.sel.len(), 2);
    }
    #[test] fn a_bar_drag_left_over_is_dropped() {
        let ctx = Context::default(); let mut app = test_app_in(&ctx, round_the_clock(&[("A", 2), ("B", 3)]));
        app.view = View::Gantt; app.drag = Some(BarDrag { row: 7, kind: DragKind::Move, origin: pos2(300.0, 100.0), cur: pos2(400.0, 100.0) });
        frame(&mut app, &ctx, vec2(900.0, 500.0)); assert!(app.drag.is_none());
    }
}
