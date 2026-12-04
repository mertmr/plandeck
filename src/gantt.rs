//! Task table (left side of the Gantt chart, and the Task Sheet view).

use crate::app::*;
use crate::model::*;
use egui::*;

pub const BAR: Color32 = Color32::from_rgb(132, 172, 226);
pub const BAR_BORDER: Color32 = Color32::from_rgb(76, 118, 190);
pub const PROGRESS: Color32 = Color32::from_rgb(30, 64, 130);
pub const CRIT: Color32 = Color32::from_rgb(232, 104, 100);
pub const CRIT_BORDER: Color32 = Color32::from_rgb(178, 40, 40);
pub const SUMMARY: Color32 = Color32::from_rgb(58, 58, 58);
pub const MANUAL: Color32 = Color32::from_rgb(120, 198, 196);
pub const MANUAL_BORDER: Color32 = Color32::from_rgb(40, 128, 126);
pub const BASELINE: Color32 = Color32::from_rgb(178, 178, 178);
pub const LINK: Color32 = Color32::from_rgb(66, 96, 156);
pub const WEEKEND: Color32 = Color32::from_rgb(242, 242, 242);
pub const TODAY: Color32 = Color32::from_rgb(52, 160, 90);

/// Draw text as "bold" by drawing it twice with a small offset.
pub fn bold_text(p: &Painter, pos: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
    p.text(pos, align, text, FontId::proportional(size), color);
    p.text(pos + vec2(0.6, 0.0), align, text, FontId::proportional(size), color);
}

/// Left margin of a view (kept blank in the current look).
pub fn draw_view_strip(ui: &Ui, rect: Rect, _label: &str) {
    ui.painter_at(rect).rect_filled(rect, 0.0, Color32::WHITE);
}

pub fn diamond(p: &Painter, c: Pos2, r: f32, fill: Color32) {
    p.add(Shape::convex_polygon(vec![pos2(c.x, c.y - r), pos2(c.x + r, c.y), pos2(c.x, c.y + r), pos2(c.x - r, c.y)], fill, Stroke::NONE));
}

/// Simple scrollbar; returns the new offset.
pub fn scrollbar(ui: &mut Ui, rect: Rect, vertical: bool, offset: f32, content: f32, view: f32, id: &str) -> f32 {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, Color32::WHITE);
    if content <= view + 0.5 {
        return 0.0;
    }
    let track = if vertical { rect.height() } else { rect.width() };
    let thumb = (view / content * track).clamp(24.0, track);
    let max_off = content - view;
    let pos = offset / max_off * (track - thumb);
    let thumb_rect = if vertical {
        Rect::from_min_size(pos2(rect.left() + 2.0, rect.top() + pos), vec2(rect.width() - 4.0, thumb))
    } else {
        Rect::from_min_size(pos2(rect.left() + pos, rect.top() + 2.0), vec2(thumb, rect.height() - 4.0))
    };
    let resp = ui.interact(rect, ui.id().with(id), Sense::click_and_drag());
    let col = if resp.dragged() || resp.hovered() { Color32::from_rgb(138, 136, 134) } else { Color32::from_rgb(200, 198, 196) };
    p.rect_filled(thumb_rect, 4.0, col);
    let mut off = offset;
    if resp.dragged() {
        let d = if vertical { resp.drag_delta().y } else { resp.drag_delta().x };
        off += d / (track - thumb).max(1.0) * max_off;
    } else if resp.clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            let v = if vertical { pp.y - rect.top() } else { pp.x - rect.left() };
            off = (v - thumb / 2.0) / (track - thumb).max(1.0) * max_off;
        }
    }
    off.clamp(0.0, max_off)
}

impl PlanApp {
    pub fn task_columns(&self) -> Vec<Col> {
        let mut v = vec![Col::Id, Col::Info];
        match self.view {
            View::Tracking => {
                if self.show_wbs {
                    v.push(Col::Wbs);
                }
                v.extend([Col::Name, Col::Pct]);
                v.extend(self.custom_cols());
                v.extend([Col::Duration, Col::Start, Col::Finish, Col::BStart, Col::BFinish]);
            }
            View::TaskSheet => {
                v.push(Col::Mode);
                if self.show_wbs {
                    v.push(Col::Wbs);
                }
                v.extend([
                    Col::Name,
                    Col::Duration,
                    Col::Start,
                    Col::Finish,
                    Col::Pct,
                    Col::Pred,
                    Col::Res,
                    Col::Work,
                    Col::Cost,
                    Col::Slack,
                    Col::BStart,
                    Col::BFinish,
                ]);
                v.extend(self.custom_cols());
            }
            _ => {
                if self.show_wbs {
                    v.push(Col::Wbs);
                }
                v.extend([Col::Name, Col::Duration, Col::Start, Col::Finish]);
                // Files with their own progress columns show them next to the dates.
                if !self.proj.custom_fields.is_empty() {
                    v.push(Col::Pct);
                    v.extend(self.custom_cols());
                }
                v.extend([Col::Pred, Col::Res]);
            }
        }
        if !self.table_order.is_empty() {
            let mut out: Vec<Col> = v.iter().copied().filter(|c| !c.movable()).collect();
            let mut rest: Vec<Col> = v.iter().copied().filter(|c| c.movable()).collect();
            rest.sort_by_key(|c| self.table_order.iter().position(|x| x == c).unwrap_or(usize::MAX));
            out.extend(rest);
            v = out;
        }
        v
    }

    pub fn task_view(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let strip = Rect::from_min_max(full.min, pos2(full.left() + 14.0, full.bottom()));
        draw_view_strip(ui, strip, self.view.label());
        let area = Rect::from_min_max(pos2(strip.right(), full.top()), full.max);
        let sheet_only = self.view == View::TaskSheet;
        let sb = 12.0;
        let cols = self.task_columns();
        let total_cols: f32 = cols.iter().map(|c| self.col_width(*c)).sum();

        let (table_rect, gantt_rect, split_rect) = if sheet_only {
            (Rect::from_min_max(area.min, pos2(area.right() - sb, area.bottom() - sb)), Rect::NOTHING, Rect::NOTHING)
        } else {
            let tw = self.table_w.clamp(120.0, (area.width() - 160.0).max(120.0));
            let t = Rect::from_min_max(area.min, pos2(area.left() + tw, area.bottom() - sb));
            let s = Rect::from_min_max(pos2(t.right(), area.top()), pos2(t.right() + 5.0, area.bottom()));
            let g = Rect::from_min_max(pos2(s.right(), area.top()), pos2(area.right() - sb, area.bottom() - sb));
            (t, g, s)
        };
        if !sheet_only {
            self.gantt_w = gantt_rect.width().max(100.0);
        }

        let vis = self.visible_rows();
        let body_h = (area.height() - HEADER_H - sb).max(10.0);
        let content_h = (vis.len() as f32 + 2.0) * ROW_H;

        // ---- scrolling with the wheel / trackpad ----
        let ctx = ui.ctx().clone();
        if let Some(hp) = ctx.pointer_hover_pos() {
            if area.contains(hp) && self.dialog.is_none() && self.palette.is_none() {
                let (d, zoom, shift) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.shift));
                let over_gantt = gantt_rect.contains(hp);
                if zoom != 1.0 && over_gantt {
                    if zoom > 1.02 {
                        self.zoom_keep_center(1);
                    } else if zoom < 0.98 {
                        self.zoom_keep_center(-1);
                    }
                } else if shift && over_gantt {
                    self.scroll_x -= d.y + d.x;
                } else {
                    self.scroll_y -= d.y;
                    if over_gantt {
                        self.scroll_x -= d.x;
                    }
                }
            }
        }
        if let Some(r) = self.pending_scroll_to.take() {
            if let Some(k) = vis.iter().position(|&v| v == r) {
                let y = k as f32 * ROW_H;
                if y < self.scroll_y {
                    self.scroll_y = y;
                } else if y + ROW_H > self.scroll_y + body_h {
                    self.scroll_y = y + ROW_H - body_h;
                }
            }
        }
        self.scroll_y = self.scroll_y.clamp(0.0, (content_h - body_h).max(0.0));
        self.scroll_x = self.scroll_x.max(0.0);

        self.draw_table(ui, table_rect, &cols, &vis);

        if !sheet_only {
            let resp = ui.interact(split_rect, ui.id().with("splitter"), Sense::drag());
            let col = if resp.hovered() || resp.dragged() { Color32::from_rgb(170, 200, 180) } else { Color32::from_rgb(225, 225, 225) };
            ui.painter().rect_filled(split_rect, 0.0, col);
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if resp.dragged() {
                self.table_w = (self.table_w + resp.drag_delta().x).clamp(120.0, total_cols + 40.0);
            }
            self.draw_gantt(ui, gantt_rect, &vis);
            let span = ((self.proj.finish_date() - self.origin()).num_minutes() as f32 / 1440.0 + 60.0) * self.ppd();
            let hr = Rect::from_min_max(pos2(gantt_rect.left(), gantt_rect.bottom()), pos2(gantt_rect.right(), area.bottom()));
            let content = span.max(self.scroll_x + gantt_rect.width());
            self.scroll_x = scrollbar(ui, hr, false, self.scroll_x, content, gantt_rect.width(), "hscroll");
            let tr = Rect::from_min_max(pos2(table_rect.left(), table_rect.bottom()), pos2(table_rect.right(), area.bottom()));
            ui.painter().rect_filled(tr, 0.0, Color32::from_rgb(246, 246, 246));
        } else {
            let hr = Rect::from_min_max(pos2(table_rect.left(), table_rect.bottom()), pos2(table_rect.right(), area.bottom()));
            ui.painter().rect_filled(hr, 0.0, Color32::from_rgb(246, 246, 246));
        }
        let vr = Rect::from_min_max(pos2(area.right() - sb, area.top() + HEADER_H), pos2(area.right(), area.bottom() - sb));
        self.scroll_y = scrollbar(ui, vr, true, self.scroll_y, content_h, body_h, "vscroll");
        let corner = Rect::from_min_max(pos2(area.right() - sb, area.top()), pos2(area.right(), area.top() + HEADER_H));
        ui.painter().rect_filled(corner, 0.0, HEADER_BG);
    }

    fn draw_table(&mut self, ui: &mut Ui, rect: Rect, cols: &[Col], vis: &[usize]) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::WHITE);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
        painter.rect_filled(header, 0.0, HEADER_BG);
        let n = self.proj.tasks.len();
        let mut col_x: Vec<(Col, f32, f32)> = vec![];
        let mut x = rect.left();
        for &c in cols {
            let w = self.col_width(c);
            col_x.push((c, x, w));
            x += w;
        }
        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        let bp = ui.painter_at(body);
        if let Some(&(_, ix, iw)) = col_x.iter().find(|c| c.0 == Col::Id) {
            bp.rect_filled(Rect::from_min_max(pos2(ix, body.top()), pos2(ix + iw, body.bottom())), 0.0, HEADER_BG);
        }

        let first = (self.scroll_y / ROW_H).floor().max(0.0) as usize;
        let count = (body.height() / ROW_H).ceil() as usize + 2;
        let wbs = if self.show_wbs { self.proj.wbs_numbers() } else { vec![] };
        let roll = if cols.contains(&Col::Cost) || cols.contains(&Col::Work) { self.proj.rollup_cost_work() } else { vec![] };
        for k in first..(first + count).min(vis.len() + 1) {
            let y = body.top() + k as f32 * ROW_H - self.scroll_y;
            let row_rect = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), ROW_H));
            if k < vis.len() {
                let i = vis[k];
                let selected = self.sel.contains(&i);
                if selected {
                    bp.rect_filled(row_rect, 0.0, SEL_BG);
                }
                for &(c, cx, cw) in &col_x {
                    let cell = Rect::from_min_size(pos2(cx, y), vec2(cw, ROW_H));
                    if c == Col::Id && selected {
                        bp.rect_filled(cell, 0.0, Color32::from_rgb(222, 238, 220));
                    }
                    self.draw_cell(ui, &bp, cell, i, c, &wbs, &roll);
                }
            }
            bp.line_segment([pos2(rect.left(), y + ROW_H), pos2(rect.right(), y + ROW_H)], Stroke::new(1.0, Color32::from_rgb(234, 234, 234)));
        }
        for &(c, cx, cw) in &col_x {
            painter.line_segment([pos2(cx + cw, rect.top() + 10.0), pos2(cx + cw, rect.top() + HEADER_H - 10.0)], Stroke::new(1.0, GRID));
            let hr = Rect::from_min_size(pos2(cx, rect.top()), vec2(cw, HEADER_H));
            let hp = painter.with_clip_rect(hr.intersect(rect));
            if c == Col::Info {
                hp.text(hr.center(), Align2::CENTER_CENTER, "ℹ", FontId::proportional(13.0), MUTED);
            } else {
                let g = hp.layout(self.col_title(c), FontId::proportional(14.0), MUTED, cw - 6.0);
                let gp = pos2(hr.left() + 5.0, hr.center().y - g.size().y / 2.0);
                hp.galley(gp, g, TEXT);
            }
            let handle = Rect::from_min_max(pos2(cx + cw - 3.0, rect.top()), pos2(cx + cw + 3.0, rect.top() + HEADER_H));
            if handle.intersects(rect) {
                let r = ui.interact(handle, ui.id().with(("colresize", c)), Sense::drag());
                if r.hovered() || r.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                }
                if r.dragged() {
                    self.col_w.insert(c, (cw + r.drag_delta().x).max(22.0));
                }
            }
        }
        painter.line_segment([pos2(rect.left(), header.bottom()), pos2(rect.right(), header.bottom())], Stroke::new(1.0, GRID));

        // ---- moving columns by dragging their headers ----
        for &(c, cx, cw) in &col_x {
            if !c.movable() {
                continue;
            }
            let hb = Rect::from_min_max(pos2(cx + 4.0, rect.top()), pos2(cx + cw - 4.0, rect.top() + HEADER_H)).intersect(rect);
            if hb.width() < 4.0 {
                continue;
            }
            let r = ui.interact(hb, ui.id().with(("colmove", c)), Sense::drag());
            if r.hovered() && self.table_col_drag.is_none() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            if r.drag_started() {
                self.table_col_drag = Some(c);
            }
        }
        if let Some(dc) = self.table_col_drag {
            let ctx = ui.ctx().clone();
            let (ptr, released, down) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.any_released(), i.pointer.primary_down()));
            let movable: Vec<(Col, f32, f32)> = col_x.iter().copied().filter(|x| x.0.movable()).collect();
            let others: Vec<(Col, f32, f32)> = movable.iter().copied().filter(|x| x.0 != dc).collect();
            if let Some(pp) = ptr {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                let target = others.iter().filter(|x| x.1 + x.2 / 2.0 < pp.x).count();
                let gap_x = if target == 0 { others.first().map(|x| x.1).unwrap_or(rect.left()) } else { others[target - 1].1 + others[target - 1].2 };
                let lp = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("table_col_drag")));
                lp.line_segment([pos2(gap_x.clamp(rect.left(), rect.right()), rect.top() + 4.0), pos2(gap_x.clamp(rect.left(), rect.right()), rect.bottom())], Stroke::new(2.0, GREEN));
                let g = lp.layout_no_wrap(self.col_title(dc), FontId::proportional(14.0), TEXT);
                let ghost = Rect::from_min_size(pos2(pp.x - 20.0, rect.top() + 6.0), vec2(g.size().x + 24.0, HEADER_H - 12.0));
                lp.rect_filled(ghost, 4.0, Color32::WHITE);
                lp.rect_stroke(ghost, 4.0, Stroke::new(1.5, GREEN), StrokeKind::Inside);
                lp.galley(pos2(ghost.left() + 12.0, ghost.center().y - g.size().y / 2.0), g, TEXT);
                ctx.request_repaint();
                if released || !down {
                    let mut order: Vec<Col> = others.iter().map(|x| x.0).collect();
                    order.insert(target.min(order.len()), dc);
                    let prev = std::mem::take(&mut self.table_order);
                    self.table_order = order.clone();
                    self.table_order.extend(prev.into_iter().filter(|c| !order.contains(c)));
                    self.table_col_drag = None;
                    self.prefs.table_order = self.table_order.clone();
                    self.save_prefs();
                }
            } else if released || !down {
                self.table_col_drag = None;
            }
        }

        // ---- interaction ----
        let resp = ui.interact(body, ui.id().with("table_body"), Sense::click_and_drag());
        let scroll_y = self.scroll_y;
        let locate = |pos: Pos2| -> (usize, Option<Col>, f32) {
            let k = ((pos.y - body.top() + scroll_y) / ROW_H).floor().max(0.0) as usize;
            let hit = col_x.iter().find(|(_, cx, cw)| pos.x >= *cx && pos.x < cx + cw);
            (k, hit.map(|c| c.0), hit.map(|c| pos.x - c.1).unwrap_or(0.0))
        };
        let mods = ui.input(|i| i.modifiers);
        if resp.clicked() || resp.secondary_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let (k, c, local_x) = locate(pos);
                if k < vis.len() {
                    let i = vis[k];
                    let t = &self.proj.tasks[i];
                    let tri_x = (t.level as f32 - 1.0) * 16.0 + 4.0;
                    let is_parent = i + 1 < n && self.proj.tasks[i + 1].level > t.level;
                    if c == Some(Col::Name) && is_parent && local_x >= tri_x - 2.0 && local_x <= tri_x + 14.0 && resp.clicked() {
                        self.proj.tasks[i].collapsed = !self.proj.tasks[i].collapsed;
                    } else if resp.secondary_clicked() {
                        if !self.sel.contains(&i) {
                            self.sel = vec![i];
                            self.anchor = Some(i);
                        }
                    } else if mods.shift {
                        let a = self.anchor.and_then(|a| vis.iter().position(|&v| v == a)).unwrap_or(k);
                        let (lo, hi) = (a.min(k), a.max(k));
                        self.sel = vis[lo..=hi].to_vec();
                    } else if mods.command {
                        if let Some(p) = self.sel.iter().position(|&s| s == i) {
                            self.sel.remove(p);
                        } else {
                            self.sel.push(i);
                        }
                        self.anchor = Some(i);
                    } else {
                        let already = self.sel.len() == 1 && self.sel[0] == i;
                        self.sel = vec![i];
                        self.anchor = Some(i);
                        if already {
                            if let Some(c) = c {
                                if c.editable() {
                                    self.start_edit(i, c);
                                }
                            }
                        }
                    }
                } else if k == vis.len() && resp.clicked() {
                    self.sel.clear();
                    self.start_edit(n, Col::Name);
                } else {
                    self.sel.clear();
                }
            }
        }
        if resp.double_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let (k, c, _) = locate(pos);
                if k < vis.len() {
                    let i = vis[k];
                    match c {
                        Some(c) if c.editable() => self.start_edit(i, c),
                        _ => {
                            self.sel = vec![i];
                            self.actions.push(Action::TaskInfo);
                        }
                    }
                }
            }
        }
        if resp.dragged() && !mods.command && !vis.is_empty() {
            if let (Some(pos), Some(a)) = (resp.interact_pointer_pos(), self.anchor) {
                let (k, _, _) = locate(pos);
                if let Some(ak) = vis.iter().position(|&v| v == a) {
                    let k = k.min(vis.len() - 1);
                    let (lo, hi) = (ak.min(k), ak.max(k));
                    self.sel = vis[lo..=hi].to_vec();
                }
            }
        }
        let mut chosen = None;
        resp.context_menu(|ui| {
            ui.set_min_width(190.0);
            for (label, act) in [
                ("ℹ  Task Information…", Action::TaskInfo),
                ("📝  Notes…", Action::Notes),
                ("➕  Insert Task", Action::InsertTask),
                ("◆  Insert Milestone", Action::InsertMilestone),
                ("🗑  Delete Task", Action::Delete),
                ("➡  Indent", Action::Indent),
                ("⬅  Outdent", Action::Outdent),
                ("🔗  Link Selected Tasks", Action::Link),
                ("✂  Unlink Tasks", Action::Unlink),
                ("📌  Manually Schedule", Action::SetMode(TaskMode::Manual)),
                ("⚙  Auto Schedule", Action::SetMode(TaskMode::Auto)),
            ] {
                if matches!(act, Action::InsertTask | Action::Indent | Action::SetMode(TaskMode::Manual)) {
                    ui.separator();
                }
                if ui.button(label).clicked() {
                    chosen = Some(act);
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                for p in [0u8, 25, 50, 75, 100] {
                    if ui.small_button(format!("{p}%")).clicked() {
                        chosen = Some(Action::Percent(p));
                    }
                }
            });
            if chosen.is_some() {
                ui.close();
            }
        });
        if let Some(a) = chosen {
            self.actions.push(a);
        }

        self.cell_editor(ui, body, &col_x, vis);
    }

    fn cell_editor(&mut self, ui: &mut Ui, body: Rect, col_x: &[(Col, f32, f32)], vis: &[usize]) {
        let n = self.proj.tasks.len();
        let Some(e) = self.edit.clone() else { return };
        if e.resource {
            return;
        }
        let k = if e.row >= n { Some(vis.len()) } else { vis.iter().position(|&v| v == e.row) };
        let (Some(k), Some(&(_, cx, cw))) = (k, col_x.iter().find(|c| c.0 == e.col)) else {
            self.edit = None;
            return;
        };
        let y = body.top() + k as f32 * ROW_H - self.scroll_y;
        let mut cell = Rect::from_min_size(pos2(cx, y), vec2(cw, ROW_H));
        if e.col == Col::Name && e.row < n {
            let indent = (self.proj.tasks[e.row].level as f32 - 1.0) * 16.0 + 14.0;
            cell.min.x += indent;
        }
        self.run_cell_editor(ui, cell, e, 13.0);
    }

    /// Text box over a cell; commits the value when done and moves to the next cell.
    pub fn run_cell_editor(&mut self, ui: &mut Ui, cell: Rect, mut e: CellEdit, font_size: f32) {
        let n = self.proj.tasks.len();
        ui.painter().rect_filled(cell, 0.0, Color32::WHITE);
        ui.painter().rect_stroke(cell, 0.0, Stroke::new(1.5, GREEN), StrokeKind::Inside);
        let id = Id::new("plandeck_cell_edit");
        let te = TextEdit::singleline(&mut e.text)
            .id(id)
            .frame(Frame::NONE)
            .font(FontId::proportional(font_size))
            .margin(vec2(4.0, ((cell.height() - font_size * 1.3) / 2.0 - 1.5).max(2.0)))
            .desired_width(cell.width() - 6.0);
        let r = ui.put(cell.shrink(1.5), te);
        if !e.focused {
            r.request_focus();
            e.focused = true;
        }
        let (enter, esc, tab, up, down) = ui.input(|i| {
            (
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Tab),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
            )
        });
        if esc {
            self.edit = None;
            return;
        }
        let finish = r.lost_focus() || ((up || down) && r.has_focus());
        if !finish {
            self.edit = Some(e);
            return;
        }
        self.edit = None;
        ui.memory_mut(|m| m.surrender_focus(id));
        let was_new = e.row >= n;
        if !self.commit_edit(&e) {
            e.focused = false;
            self.edit = Some(e);
            return;
        }
        if was_new && enter {
            self.start_edit(self.proj.tasks.len(), Col::Name);
        } else if tab {
            let cols = self.task_columns();
            if let Some(p) = cols.iter().position(|c| *c == e.col) {
                if let Some(next) = cols[p + 1..].iter().find(|c| c.editable()) {
                    let row = if was_new { self.proj.tasks.len().saturating_sub(1) } else { e.row };
                    self.sel = vec![row];
                    self.start_edit(row, *next);
                }
            }
        } else if (enter || down) && !was_new {
            let vis = self.visible_rows();
            if let Some(p) = vis.iter().position(|&v| v == e.row) {
                if let Some(&nx) = vis.get(p + 1) {
                    self.sel = vec![nx];
                    self.anchor = Some(nx);
                    self.pending_scroll_to = Some(nx);
                } else {
                    self.sel.clear();
                }
            }
        } else if up && !was_new {
            let vis = self.visible_rows();
            if let Some(p) = vis.iter().position(|&v| v == e.row) {
                if p > 0 {
                    self.sel = vec![vis[p - 1]];
                    self.pending_scroll_to = Some(vis[p - 1]);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_cell(&self, ui: &Ui, bp: &Painter, cell: Rect, i: usize, c: Col, wbs: &[String], roll: &[(f64, f64)]) {
        let p = bp.with_clip_rect(cell.intersect(bp.clip_rect()));
        let t = &self.proj.tasks[i];
        let n = self.proj.tasks.len();
        let font = FontId::proportional(14.0);
        let lc = pos2(cell.left() + 5.0, cell.center().y);
        let is_parent = i + 1 < n && self.proj.tasks[i + 1].level > t.level;
        match c {
            Col::Id => {
                p.text(cell.center(), Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(12.0), MUTED);
            }
            Col::Info => {
                let mut icons: Vec<(&str, Color32, String)> = vec![];
                if t.percent >= 100 && !t.summary {
                    icons.push(("✔", Color32::from_rgb(40, 140, 70), "This task is complete.".into()));
                }
                if !t.notes.is_empty() {
                    icons.push(("📝", Color32::from_rgb(160, 120, 40), format!("Notes: {}", t.notes)));
                }
                if t.overallocated {
                    icons.push(("⚠", Color32::from_rgb(210, 50, 50), "A resource on this task has overlapping work (overallocated).".into()));
                }
                let mut x = cell.left() + 2.0;
                for (ic, col, _) in icons.iter().take(2) {
                    p.text(pos2(x, cell.center().y), Align2::LEFT_CENTER, *ic, FontId::proportional(11.0), *col);
                    x += 11.0;
                }
                if !icons.is_empty() && ui.rect_contains_pointer(cell) && ui.ctx().dragged_id().is_none() {
                    let tip: Vec<String> = icons.iter().map(|x| x.2.clone()).collect();
                    egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), Id::new("infotip"), PopupAnchor::Pointer).show(|ui| {
                        for s in tip {
                            ui.label(s);
                        }
                    });
                }
            }
            Col::Mode => {
                let c0 = cell.center();
                if t.summary {
                    p.rect_filled(Rect::from_center_size(c0, vec2(16.0, 5.0)), 0.0, SUMMARY);
                } else if t.mode == TaskMode::Manual {
                    p.text(c0, Align2::CENTER_CENTER, "📌", FontId::proportional(12.0), Color32::from_rgb(60, 120, 140));
                } else {
                    let r = Rect::from_center_size(c0 - vec2(3.0, 0.0), vec2(12.0, 7.0));
                    p.rect_filled(r, 1.0, BAR_BORDER);
                    p.add(Shape::convex_polygon(
                        vec![pos2(r.right() + 1.0, c0.y - 5.0), pos2(r.right() + 7.0, c0.y), pos2(r.right() + 1.0, c0.y + 5.0)],
                        BAR_BORDER,
                        Stroke::NONE,
                    ));
                }
            }
            Col::Wbs => {
                p.text(lc, Align2::LEFT_CENTER, wbs.get(i).cloned().unwrap_or_default(), font, TEXT);
            }
            Col::Name => {
                let indent = (t.level as f32 - 1.0) * 16.0;
                let tx = cell.left() + indent + 18.0;
                if is_parent {
                    let cx = cell.left() + indent + 9.0;
                    let cy = cell.center().y;
                    let col = Color32::from_rgb(90, 90, 90);
                    if t.collapsed {
                        p.add(Shape::convex_polygon(vec![pos2(cx - 3.0, cy - 5.0), pos2(cx + 3.0, cy), pos2(cx - 3.0, cy + 5.0)], col, Stroke::NONE));
                    } else {
                        p.add(Shape::convex_polygon(vec![pos2(cx - 5.0, cy - 3.0), pos2(cx + 5.0, cy - 3.0), pos2(cx, cy + 3.0)], col, Stroke::NONE));
                    }
                }
                if t.summary {
                    bold_text(&p, pos2(tx, cell.center().y), Align2::LEFT_CENTER, &t.name, 13.0, TEXT);
                } else {
                    p.text(pos2(tx, cell.center().y), Align2::LEFT_CENTER, &t.name, font, TEXT);
                }
            }
            Col::Work => {
                let s = format!("{} hrs", fmt_num(roll.get(i).map(|r| r.1).unwrap_or(0.0)));
                p.text(lc, Align2::LEFT_CENTER, s, font, TEXT);
            }
            Col::Cost => {
                let s = money(roll.get(i).map(|r| r.0).unwrap_or(0.0), &self.proj.currency);
                p.text(pos2(cell.right() - 5.0, cell.center().y), Align2::RIGHT_CENTER, s, font, TEXT);
            }
            _ => {
                let s = self.cell_text(i, c);
                let col = if c == Col::Slack && t.slack <= 0 && !t.summary { CRIT_BORDER } else { TEXT };
                if t.summary {
                    bold_text(&p, lc, Align2::LEFT_CENTER, &s, 13.0, col);
                } else {
                    p.text(lc, Align2::LEFT_CENTER, s, font, col);
                }
            }
        }
    }
}
