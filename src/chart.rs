//! Gantt chart drawing and bar dragging, plus the timeline strip.

use crate::app::*;
use crate::gantt::*;
use crate::modern::{md, rg, sb};
use crate::model::*;
use crate::report::finish_day;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use egui::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Year,
    Month,
    Week,
    Day,
}

fn unit_start(u: Unit, d: NaiveDate) -> NaiveDate {
    match u {
        Unit::Year => NaiveDate::from_ymd_opt(d.year(), 1, 1).unwrap(),
        Unit::Month => NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap(),
        Unit::Week => week_start(d),
        Unit::Day => d,
    }
}

fn unit_next(u: Unit, d: NaiveDate) -> NaiveDate {
    match u {
        Unit::Year => NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap(),
        Unit::Month => {
            if d.month() == 12 {
                NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap()
            } else {
                NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1).unwrap()
            }
        }
        Unit::Week => d + Duration::days(7),
        Unit::Day => d + Duration::days(1),
    }
}

fn arrow_head(p: &Painter, tip: Pos2, dir: Vec2, color: Color32) {
    let d = dir.normalized();
    let n = vec2(-d.y, d.x);
    let a = tip - d * 6.0 + n * 3.5;
    let b = tip - d * 6.0 - n * 3.5;
    p.add(Shape::convex_polygon(vec![tip, a, b], color, Stroke::NONE));
}

fn drag_label(p: &Painter, pos: Pos2, text: &str) {
    let g = p.layout_no_wrap(text.to_string(), FontId::proportional(11.5), th().ink);
    let r = Rect::from_min_size(pos, g.size() + vec2(10.0, 6.0));
    p.rect_filled(r, 6.0, th().raised);
    p.rect_stroke(r, 6.0, Stroke::new(1.0, th().line_strong), StrokeKind::Inside);
    p.galley(pos + vec2(5.0, 3.0), g, th().ink);
}

fn bar_label(p: &Painter, left_center: Pos2, text: &str) {
    let g = p.layout_no_wrap(text.to_string(), rg(11.5), th().ink2);
    let r = Rect::from_min_size(pos2(left_center.x - 3.0, left_center.y - g.size().y / 2.0 - 1.0), g.size() + vec2(6.0, 2.0));
    p.rect_filled(r, 4.0, th().surface.gamma_multiply(0.85));
    p.galley(pos2(left_center.x, left_center.y - g.size().y / 2.0), g, th().ink2);
}

struct Geo {
    x0: f32,
    x1: f32,
    cy: f32,
    ms: bool,
}

impl PlanApp {
    pub fn draw_gantt(&mut self, ui: &mut Ui, rect: Rect, vis: &[usize]) {
        let ppd = self.ppd();
        let origin = self.origin();
        let sx = self.scroll_x;
        let sy = self.scroll_y;
        let x_of = move |dt: NaiveDateTime| rect.left() + (dt - origin).num_minutes() as f32 / 1440.0 * ppd - sx;
        let date_at = move |x: f32| origin + Duration::minutes((((x - rect.left() + sx) / ppd) * 1440.0) as i64);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, th().surface);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        let bp = ui.painter_at(body);
        let cal = self.proj.calendar();
        let row_y = move |k: usize| body.top() + k as f32 * ROW_H - sy;

        let d0 = date_at(rect.left()).date() - Duration::days(1);
        let d1 = date_at(rect.right()).date() + Duration::days(1);

        if ppd >= 3.0 {
            let mut d = d0;
            while d <= d1 {
                if !cal.is_work_day(d) {
                    let x0 = x_of(d.and_hms_opt(0, 0, 0).unwrap());
                    bp.rect_filled(Rect::from_min_max(pos2(x0, body.top()), pos2(x0 + ppd, body.bottom())), 0.0, th().weekend);
                }
                d += Duration::days(1);
            }
        }

        // ---- timescale header ----
        painter.rect_filled(header, 0.0, th().sunken);
        let (top_u, bot_u) = if ppd >= 14.0 {
            (Unit::Week, Unit::Day)
        } else if ppd >= 4.0 {
            (Unit::Month, Unit::Week)
        } else {
            (Unit::Year, Unit::Month)
        };
        for (tier, u) in [(0, top_u), (1, bot_u)] {
            let ty = header.top() + tier as f32 * 20.0;
            let mut d = unit_start(u, d0);
            let mut guard = 0;
            while d <= d1 && guard < 3000 {
                guard += 1;
                let nx = unit_next(u, d);
                let xa = x_of(d.and_hms_opt(0, 0, 0).unwrap());
                let xb = x_of(nx.and_hms_opt(0, 0, 0).unwrap());
                let cell = Rect::from_min_max(pos2(xa, ty), pos2(xb, ty + 20.0));
                let w = xb - xa;
                let first_char = |s: String| s.chars().next().map(|c| c.to_string()).unwrap_or_default();
                let label = match (tier, u) {
                    (0, Unit::Week) => d.format("%b %-d, '%y").to_string(),
                    (0, Unit::Month) => {
                        if w > 90.0 {
                            d.format("%B %Y").to_string()
                        } else {
                            d.format("%b '%y").to_string()
                        }
                    }
                    (0, _) => d.format("%Y").to_string(),
                    (1, Unit::Day) => {
                        if w >= 34.0 {
                            d.format("%a %-d").to_string()
                        } else {
                            first_char(d.format("%a").to_string())
                        }
                    }
                    (1, Unit::Week) => {
                        if w >= 44.0 {
                            d.format("%b %-d").to_string()
                        } else {
                            d.format("%-d").to_string()
                        }
                    }
                    _ => {
                        if w >= 26.0 {
                            d.format("%b").to_string()
                        } else {
                            first_char(d.format("%b").to_string())
                        }
                    }
                };
                let hp = painter.with_clip_rect(cell.intersect(header));
                if tier == 0 {
                    hp.text(pos2(xa + 8.0, cell.center().y + 2.0), Align2::LEFT_CENTER, label, sb(12.0), th().ink);
                    painter.line_segment([pos2(xa, ty + 4.0), pos2(xa, ty + 20.0)], Stroke::new(1.0, th().line));
                } else {
                    let is_today = u == Unit::Day && d == self.today;
                    if is_today {
                        hp.rect_filled(Rect::from_center_size(cell.center(), vec2((w - 4.0).min(46.0), 18.0)), 9.0, th().accent);
                    }
                    let (font, col) = if is_today { (sb(11.0), th().on_accent) } else if u == Unit::Day && !cal.is_work_day(d) { (rg(11.0), th().ink3) } else { (md(11.0), th().ink2) };
                    hp.text(cell.center(), Align2::CENTER_CENTER, label, font, col);
                }
                if tier == 1 && (u == Unit::Week || u == Unit::Month) {
                    bp.line_segment([pos2(xa, body.top()), pos2(xa, body.bottom())], Stroke::new(1.0, th().line));
                }
                d = nx;
            }
        }
        painter.line_segment([pos2(rect.left(), header.bottom()), pos2(rect.right(), header.bottom())], Stroke::new(1.0, th().line));

        let tx = x_of(self.today.and_hms_opt(12, 0, 0).unwrap());
        if tx > body.left() && tx < body.right() {
            bp.line_segment([pos2(tx, body.top()), pos2(tx, body.bottom())], Stroke::new(1.5, th().accent.gamma_multiply(0.7)));
            bp.circle_filled(pos2(tx, body.top() + 1.0), 4.0, th().accent);
        }

        let tracking = self.view == View::Tracking || self.show_baseline;
        let crit_on = self.show_critical || self.view == View::Tracking;

        // rows on screen
        let first_k = ((sy / ROW_H).floor().max(0.0) as usize).min(vis.len());
        let last_k = (((sy + body.height()) / ROW_H).ceil().max(0.0) as usize + 1).clamp(first_k, vis.len());
        let picked = self.selected_rows();
        for (k, &i) in vis.iter().enumerate().take(last_k).skip(first_k) {
            if picked[i] {
                bp.rect_filled(Rect::from_min_size(pos2(body.left(), row_y(k)), vec2(body.width(), ROW_H)), 0.0, th().accent_soft);
            }
        }

        let mut geo: HashMap<u32, (usize, Geo)> = HashMap::new();
        for (k, &i) in vis.iter().enumerate() {
            let t = &self.proj.tasks[i];
            let cy = row_y(k) + ROW_H / 2.0 - if tracking && !t.summary { 3.0 } else { 0.0 };
            let ms = t.is_milestone();
            let x0 = x_of(t.start);
            let x1 = if ms { x0 } else { x_of(t.finish).max(x0 + 2.0) };
            geo.insert(t.uid, (k, Geo { x0, x1, cy, ms }));
        }

        // ---- links ----
        let crit_uid: HashSet<u32> = if crit_on { self.proj.tasks.iter().filter(|t| t.critical && !t.summary).map(|t| t.uid).collect() } else { HashSet::new() };
        for &i in vis.iter() {
            let s = &self.proj.tasks[i];
            let Some((ks, gs)) = geo.get(&s.uid) else { continue };
            for l in &s.preds {
                let Some((kp, gp)) = geo.get(&l.pred) else { continue };
                let y_top = row_y(*ks).min(row_y(*kp));
                let y_bot = row_y(*ks).max(row_y(*kp)) + ROW_H;
                if y_bot < body.top() || y_top > body.bottom() {
                    continue;
                }
                let col = if crit_on && crit_uid.contains(&s.uid) && crit_uid.contains(&l.pred) { th().danger } else { th().link };
                let down = ks > kp;
                let pad = |g: &Geo| if g.ms { 6.0 } else { 0.0 };
                let (pfx, psx) = (gp.x1 + pad(gp), gp.x0 - pad(gp));
                let (sfx, ssx) = (gs.x1 + pad(gs), gs.x0 - pad(gs));
                let mid_y = if down { row_y(*ks) } else { row_y(*ks) + ROW_H };
                let (pts, tip_dir): (Vec<Pos2>, Vec2) = match l.kind {
                    LinkType::FS => {
                        let tx = if gs.ms { gs.x0 } else { (ssx + 5.0).min((gs.x0 + gs.x1) / 2.0) };
                        if tx >= pfx + 4.0 {
                            let off = 7.0;
                            let ey = if down { gs.cy - off } else { gs.cy + off };
                            (vec![pos2(pfx, gp.cy), pos2(tx, gp.cy), pos2(tx, ey)], if down { vec2(0.0, 1.0) } else { vec2(0.0, -1.0) })
                        } else {
                            (
                                vec![
                                    pos2(pfx, gp.cy),
                                    pos2(pfx + 7.0, gp.cy),
                                    pos2(pfx + 7.0, mid_y),
                                    pos2(ssx - 9.0, mid_y),
                                    pos2(ssx - 9.0, gs.cy),
                                    pos2(ssx - 1.0, gs.cy),
                                ],
                                vec2(1.0, 0.0),
                            )
                        }
                    }
                    LinkType::SS => {
                        let lx = psx.min(ssx) - 9.0;
                        (vec![pos2(psx, gp.cy), pos2(lx, gp.cy), pos2(lx, gs.cy), pos2(ssx - 1.0, gs.cy)], vec2(1.0, 0.0))
                    }
                    LinkType::FF => {
                        let rx = pfx.max(sfx) + 9.0;
                        (vec![pos2(pfx, gp.cy), pos2(rx, gp.cy), pos2(rx, gs.cy), pos2(sfx + 1.0, gs.cy)], vec2(-1.0, 0.0))
                    }
                    LinkType::SF => (
                        vec![
                            pos2(psx, gp.cy),
                            pos2(psx - 7.0, gp.cy),
                            pos2(psx - 7.0, mid_y),
                            pos2(sfx + 9.0, mid_y),
                            pos2(sfx + 9.0, gs.cy),
                            pos2(sfx + 1.0, gs.cy),
                        ],
                        vec2(-1.0, 0.0),
                    ),
                };
                bp.add(Shape::line(pts.clone(), Stroke::new(1.0, col)));
                arrow_head(&bp, *pts.last().unwrap(), tip_dir, col);
            }
        }

        // ---- bars ----
        let phases = self.phase_colors();
        for (k, &i) in vis.iter().enumerate() {
            let y = row_y(k);
            if y + ROW_H < body.top() || y > body.bottom() {
                continue;
            }
            let t = &self.proj.tasks[i];
            let g = &geo[&t.uid].1;
            let cy = g.cy;
            if tracking && !t.summary {
                if let Some((bs, bf)) = t.baseline {
                    let bx0 = x_of(bs);
                    if bs == bf {
                        diamond(&bp, pos2(bx0, cy + 10.0), 4.5, th().baseline);
                    } else {
                        let bx1 = x_of(bf).max(bx0 + 2.0);
                        bp.rect_filled(Rect::from_min_max(pos2(bx0, cy + 8.0), pos2(bx1, cy + 12.0)), 2.0, th().baseline);
                    }
                }
            }
            let pc = phases[i];
            if t.summary {
                let col = if crit_on && t.critical { th().danger } else { deepen(pc) };
                let r = Rect::from_min_max(pos2(g.x0, cy - 4.0), pos2(g.x1, cy + 3.0));
                bp.rect_filled(r, 2.0, mix(col, th().surface, 0.6));
                if t.percent > 0 {
                    let w = (g.x1 - g.x0) * t.percent as f32 / 100.0;
                    bp.rect_filled(Rect::from_min_max(r.min, pos2(g.x0 + w, r.bottom())), 2.0, col);
                }
                for (x, dir) in [(g.x0, 1.0), (g.x1, -1.0)] {
                    bp.add(Shape::convex_polygon(vec![pos2(x, cy - 4.0), pos2(x + 6.0 * dir, cy - 4.0), pos2(x, cy + 7.0)], col, Stroke::NONE));
                }
            } else if g.ms {
                let col = if crit_on && t.critical { th().danger } else { pc };
                diamond(&bp, pos2(g.x0, cy), 9.0, th().surface);
                diamond(&bp, pos2(g.x0, cy), 7.0, col);
                bar_label(&bp, pos2(g.x0 + 13.0, cy), &t.start.format("%b %-d").to_string());
            } else {
                let h = if tracking { 6.0 } else { 9.0 };
                let r = Rect::from_min_max(pos2(g.x0, cy - h), pos2(g.x1, cy + h));
                let base = if t.mode == TaskMode::Manual { th().manual } else { pc };
                let rad = if tracking { 3.0 } else { 5.0 };
                bp.rect_filled(r, rad, mix(base, th().surface, if th().dark { 0.62 } else { 0.72 }));
                if t.percent > 0 {
                    let w = ((g.x1 - g.x0) * t.percent as f32 / 100.0).max(rad * 2.0).min(r.width());
                    bp.rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), rad, base);
                }
                if crit_on && t.critical {
                    bp.rect_stroke(r.expand(1.0), rad + 1.0, Stroke::new(1.5, th().danger), StrokeKind::Outside);
                } else if t.mode == TaskMode::Manual {
                    bp.rect_stroke(r, rad, Stroke::new(1.0, deepen(base)), StrokeKind::Inside);
                }
                if !tracking && r.width() > 34.0 && t.percent > 0 && t.percent < 100 {
                    let txt = format!("{}%", t.percent);
                    let inside = t.percent >= 40;
                    let pw = (g.x1 - g.x0) * t.percent as f32 / 100.0;
                    if inside {
                        bp.with_clip_rect(r).text(pos2(g.x0 + pw - 6.0, cy), Align2::RIGHT_CENTER, txt, sb(10.5), Color32::WHITE);
                    } else if r.width() - pw > 34.0 {
                        bp.with_clip_rect(r).text(pos2(g.x0 + pw + 6.0, cy), Align2::LEFT_CENTER, txt, sb(10.5), deepen(base));
                    }
                }
                let label = self.proj.resource_names(t);
                if !label.is_empty() {
                    bar_label(&bp, pos2(g.x1 + 8.0, cy), &label);
                } else if tracking && t.percent > 0 {
                    bp.text(pos2(g.x1 + 6.0, cy), Align2::LEFT_CENTER, format!("{}%", t.percent), rg(11.5), th().ink2);
                }
            }
            // deadline: a downward arrow, as in Project (red once the task finishes after it)
            if let Some(d) = t.deadline {
                let x = x_of(d);
                let col = if t.deadline_missed() { th().danger } else { th().success };
                let top = cy - 11.0;
                bp.add(Shape::convex_polygon(vec![pos2(x - 4.5, top - 5.0), pos2(x + 4.5, top - 5.0), pos2(x, top + 1.0)], col, Stroke::NONE));
                bp.line_segment([pos2(x, top - 9.0), pos2(x, top - 4.0)], Stroke::new(1.5, col));
            }
        }

        // ---- interaction ----
        let resp = ui.interact(body, ui.id().with("gantt_body"), Sense::click_and_drag());
        let tasks = &self.proj.tasks;
        let hit = |pos: Pos2| -> Option<(usize, bool)> {
            let k = ((pos.y - body.top() + sy) / ROW_H).floor();
            if k < 0.0 {
                return None;
            }
            let i = *vis.get(k as usize)?;
            let t = &tasks[i];
            let g = &geo.get(&t.uid)?.1;
            let pad = if g.ms { 7.0 } else { 3.0 };
            if pos.x >= g.x0 - pad && pos.x <= g.x1 + pad {
                let edge = !g.ms && !t.summary && (pos.x - g.x1).abs() <= 5.0 && (g.x1 - g.x0) > 8.0;
                Some((i, edge))
            } else {
                None
            }
        };
        // the little dot at the end of a bar: drag it onto another bar to link them
        let handle_at = |i: usize| -> Option<Pos2> {
            let t = &tasks[i];
            if t.summary {
                return None;
            }
            let k = vis.iter().position(|&v| v == i)?;
            let g = &geo.get(&t.uid)?.1;
            Some(pos2(g.x1 + if g.ms { 14.0 } else { 11.0 }, body.top() + k as f32 * ROW_H - sy + ROW_H / 2.0))
        };
        let hit_handle = |pos: Pos2| -> Option<usize> {
            let k = ((pos.y - body.top() + sy) / ROW_H).floor();
            if k < 0.0 {
                return None;
            }
            let i = *vis.get(k as usize)?;
            handle_at(i).filter(|c| c.distance(pos) <= 8.0).map(|_| i)
        };
        let hover = resp.hover_pos();
        let simple = self.simple();
        if let (Some(hp), None) = (hover, &self.drag) {
            let on_handle = hit_handle(hp);
            let near = on_handle.or_else(|| hit(hp).map(|h| h.0));
            if let Some(c) = near.and_then(handle_at) {
                let lp = ui.painter().clone().with_layer_id(LayerId::new(Order::Middle, Id::new("link_handle"))).with_clip_rect(body);
                let big = on_handle.is_some();
                lp.circle_filled(c, if big { 6.5 } else { 5.0 }, th().surface);
                lp.circle_stroke(c, if big { 6.5 } else { 5.0 }, Stroke::new(2.0, th().accent));
                if big {
                    lp.circle_filled(c, 2.5, th().accent);
                }
            }
            if let Some(i) = on_handle {
                ui.ctx().set_cursor_icon(CursorIcon::Alias);
                let name = tasks[i].name.clone();
                egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), Id::new("bartip"), PopupAnchor::Pointer).show(|ui| {
                    ui.label(RichText::new("Link to another task").strong());
                    ui.label(format!("Drag this dot onto another bar: that task will come after \"{name}\"."));
                });
            } else if let Some((i, edge)) = hit(hp) {
                let t = &tasks[i];
                if !t.summary {
                    ui.ctx().set_cursor_icon(if edge { CursorIcon::ResizeHorizontal } else { CursorIcon::Grab });
                }
                let tip = if simple {
                    let today = self.today;
                    let span = if t.is_milestone() {
                        crate::easy::friendly_date(t.start.date(), today)
                    } else {
                        format!("{} → {}  ({})", crate::easy::friendly_date(t.start.date(), today), crate::easy::friendly_date(finish_day(t.start, t.finish), today), self.proj.fmt_dur(t.duration))
                    };
                    format!("{}\n{}{}", t.name, span, if t.percent > 0 { format!("\n{}% done", t.percent) } else { String::new() })
                } else {
                    format!(
                        "{}\nStart:  {}\nFinish: {}\nDuration: {}{}",
                        t.name,
                        fmt_date(t.start),
                        fmt_date_short(finish_day(t.start, t.finish)),
                        self.proj.fmt_dur(t.duration),
                        if t.percent > 0 { format!("\n{}% complete", t.percent) } else { String::new() }
                    )
                };
                let summary = t.summary;
                let why = self.why_dates(i);
                egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), Id::new("bartip"), PopupAnchor::Pointer).show(|ui| {
                    ui.set_max_width(340.0);
                    ui.label(tip);
                    if !why.is_empty() {
                        ui.add_space(2.0);
                        ui.label(RichText::new("Why these dates?").size(11.5).strong().color(th().ink2));
                        for line in &why {
                            ui.label(RichText::new(line).size(11.5).color(th().ink2));
                        }
                    }
                    if !summary {
                        ui.add_space(2.0);
                        ui.label(RichText::new("Drag to move · drag the right end to make it longer\nDrag the dot at its end onto another bar to link them").size(11.0).color(th().ink3));
                    }
                });
            }
        }
        // the task a drag started on (by UID), and whether it started as a move
        let meta_id = Id::new("bar_drag_meta");
        let mut new_drag = None;
        if resp.drag_started() {
            let press = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            if let Some(p) = press {
                if let Some(i) = hit_handle(p) {
                    let o = handle_at(i).unwrap_or(p);
                    new_drag = Some(BarDrag { row: i, kind: DragKind::Link, origin: o, cur: p });
                } else if let Some((i, edge)) = hit(p) {
                    if !tasks[i].summary {
                        new_drag = Some(BarDrag { row: i, kind: if edge { DragKind::Resize } else { DragKind::Move }, origin: p, cur: p });
                    }
                }
            }
        }
        // a bar drag lasts as long as this press: one left over (the view changed mid-drag) is
        // dropped, and a new press starts afresh
        if resp.drag_started() || !(resp.dragged() || resp.drag_stopped()) {
            self.drag = None;
        }
        if let Some(d) = new_drag {
            self.sel = vec![d.row];
            self.anchor = Some(d.row);
            let meta = (tasks[d.row].uid, d.kind == DragKind::Move);
            ui.ctx().data_mut(|m| m.insert_temp(meta_id, meta));
            self.drag = Some(d);
        }
        let (drag_uid, from_move) = ui.ctx().data(|m| m.get_temp::<(u32, bool)>(meta_id)).unwrap_or((0, false));
        // follow the task by UID: undo or another change may have moved it to another row; a
        // task that is gone, hidden or now a summary ends the drag
        if let Some(d) = &mut self.drag {
            match tasks.iter().position(|t| t.uid == drag_uid).filter(|&i| !tasks[i].summary && geo.contains_key(&drag_uid)) {
                Some(i) => d.row = i,
                None => self.drag = None,
            }
        }
        let drop_target = self.drag.as_ref().and_then(|d| hit(d.cur).map(|h| h.0).filter(|&j| j != d.row));
        if let Some(d) = &mut self.drag {
            if let Some(p) = resp.interact_pointer_pos().or(hover) {
                d.cur = p;
                // dragging a bar up or down links it instead; back near its row it moves again
                if from_move && d.kind != DragKind::Resize {
                    d.kind = if (p.y - d.origin.y).abs() > ROW_H * 0.9 { DragKind::Link } else { DragKind::Move };
                }
            }
            ui.ctx().set_cursor_icon(match d.kind {
                DragKind::Resize => CursorIcon::ResizeHorizontal,
                DragKind::Move => CursorIcon::Grabbing,
                DragKind::Link => CursorIcon::Alias,
            });
        }
        if let Some(d) = self.drag.clone() {
            let days = ((d.cur.x - d.origin.x) / ppd).round() as i64;
            let k = vis.iter().position(|&v| v == d.row).unwrap_or(0);
            let cy = row_y(k) + ROW_H / 2.0;
            match d.kind {
                DragKind::Move if self.proj.tasks[d.row].actual_start.is_some() => {
                    drag_label(&bp, d.cur + vec2(12.0, 4.0), "Already started – it stays where it started\nDrag up or down onto a bar to link it");
                }
                DragKind::Move => {
                    let (ns, nf) = self.preview_move(d.row, days);
                    let r = Rect::from_min_max(pos2(x_of(ns), cy - 7.0), pos2(x_of(nf).max(x_of(ns) + 2.0), cy + 7.0));
                    bp.rect_stroke(r, 1.0, Stroke::new(1.5, th().ink), StrokeKind::Outside);
                    drag_label(&bp, r.right_top() + vec2(8.0, -16.0), &format!("Start: {}\nFinish: {}", fmt_date(ns), fmt_date_short(finish_day(ns, nf))));
                }
                DragKind::Resize => {
                    let (nf, dur) = self.preview_resize(d.row, days);
                    let x0 = x_of(self.proj.tasks[d.row].start);
                    let r = Rect::from_min_max(pos2(x0, cy - 7.0), pos2(x_of(nf).max(x0 + 2.0), cy + 7.0));
                    bp.rect_stroke(r, 1.0, Stroke::new(1.5, th().ink), StrokeKind::Outside);
                    let finish = finish_day(self.proj.tasks[d.row].start, nf);
                    drag_label(&bp, r.right_top() + vec2(8.0, -16.0), &format!("Finish: {}\nDuration: {}", fmt_date_short(finish), self.proj.fmt_dur(dur)));
                }
                DragKind::Link => {
                    if let Some(j) = drop_target {
                        if let (Some(kj), Some((_, g))) = (vis.iter().position(|&v| v == j), geo.get(&self.proj.tasks[j].uid)) {
                            let cyj = row_y(kj) + ROW_H / 2.0;
                            let r = Rect::from_min_max(pos2(g.x0 - 4.0, cyj - 11.0), pos2(g.x1.max(g.x0 + 8.0) + 4.0, cyj + 11.0));
                            bp.rect_stroke(r, 6.0, Stroke::new(2.0, th().accent), StrokeKind::Outside);
                        }
                    }
                    bp.circle_filled(d.origin, 4.0, th().accent);
                    bp.extend(Shape::dashed_line(&[d.origin, d.cur], Stroke::new(1.5, th().link), 4.0, 3.0));
                    let name = &self.proj.tasks[d.row].name;
                    let txt = match (drop_target, simple) {
                        (Some(j), true) => format!("\"{}\" will come after\n\"{}\"", self.proj.tasks[j].name, name),
                        (Some(j), false) => format!("Finish-to-Start link\nFrom: {}\nTo: {}", name, self.proj.tasks[j].name),
                        (None, _) => format!("Link from: {}\nDrop on another task's bar", name),
                    };
                    drag_label(&bp, d.cur + vec2(12.0, 4.0), &txt);
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(d) = self.drag.take() {
                let days = ((d.cur.x - d.origin.x) / ppd).round() as i64;
                match d.kind {
                    DragKind::Move if days != 0 => self.drop_move(d.row, days),
                    DragKind::Resize if days != 0 => {
                        let (_, dur) = self.preview_resize(d.row, days);
                        if dur != self.proj.tasks[d.row].duration {
                            self.checkpoint();
                            self.proj.set_duration(d.row, dur);
                            self.changed();
                        }
                    }
                    DragKind::Link => {
                        if let Some(j) = drop_target {
                            let pu = self.proj.tasks[d.row].uid;
                            let su = self.proj.tasks[j].uid;
                            if self.proj.tasks[j].preds.iter().any(|l| l.pred == pu) {
                                self.status = "Those tasks are already linked.".into();
                            } else if self.proj.creates_cycle(pu, su) {
                                self.status = "That link would create a loop, so it wasn't added.".into();
                            } else {
                                self.checkpoint();
                                self.proj.tasks[j].preds.push(crate::model::Link { pred: pu, kind: LinkType::FS, lag: 0 });
                                self.changed();
                                self.status = format!("Linked '{}' → '{}'", self.proj.tasks[d.row].name, self.proj.tasks[j].name);
                            }
                        } else {
                            self.status = "Nothing linked – drop on another task's bar to link them.".into();
                        }
                    }
                    _ => {}
                }
            }
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let k = ((p.y - body.top() + sy) / ROW_H).floor();
                if k >= 0.0 {
                    if let Some(&i) = vis.get(k as usize) {
                        self.sel = vec![i];
                        self.anchor = Some(i);
                    }
                }
            }
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let k = ((p.y - body.top() + sy) / ROW_H).floor();
                if k >= 0.0 {
                    if let Some(&i) = vis.get(k as usize) {
                        self.sel = vec![i];
                        self.actions.push(Action::TaskInfo);
                    }
                }
            }
        }
    }

    /// Dropping a moved bar: an automatic task starts no earlier than where it was dropped, a
    /// manual one starts there. A task that has started stays put, as its actual start fixes it.
    fn drop_move(&mut self, row: usize, days: i64) {
        if self.proj.tasks[row].actual_start.is_some() {
            self.status = format!("'{}' has already started, so it stays where it started. To change when it started, edit its actual start in Task Information.", self.proj.tasks[row].name);
            return;
        }
        let (ns, _) = self.preview_move(row, days);
        self.checkpoint();
        self.proj.set_start(row, ns);
        self.changed();
        self.status = if self.proj.tasks[row].mode == TaskMode::Manual {
            format!("Moved '{}' – it starts {}", self.proj.tasks[row].name, fmt_date(ns))
        } else {
            format!("Moved '{}' – it starts no earlier than {}", self.proj.tasks[row].name, fmt_date(ns))
        };
    }

    fn preview_move(&self, row: usize, days: i64) -> (NaiveDateTime, NaiveDateTime) {
        let t = &self.proj.tasks[row];
        let cal = self.proj.task_calendar(t);
        let mut d = t.start.date() + Duration::days(days);
        let mut guard = 0;
        while !cal.is_work_day(d) && guard < 30 {
            d += Duration::days(if days >= 0 { 1 } else { -1 });
            guard += 1;
        }
        let ns = cal.day_start(d);
        let nf = if t.duration == 0 { ns } else { cal.add(ns, t.duration) };
        (ns, nf)
    }

    fn preview_resize(&self, row: usize, days: i64) -> (NaiveDateTime, i64) {
        let t = &self.proj.tasks[row];
        let cal = self.proj.task_calendar(t);
        let mut d = finish_day(t.start, t.finish) + Duration::days(days);
        let mut guard = 0;
        while !cal.is_work_day(d) && guard < 30 {
            d -= Duration::days(1);
            guard += 1;
        }
        let dur = cal.work_between(t.start, cal.day_end(d)).max(cal.day_minutes(t.start.date()).max(60));
        (cal.add(t.start, dur), dur)
    }

    pub fn timeline(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, th().surface);
        p.line_segment([rect.left_bottom() - vec2(0.0, 1.0), rect.right_bottom() - vec2(0.0, 1.0)], Stroke::new(1.0, th().line));
        let strip = Rect::from_min_max(rect.min, pos2(rect.left() + 22.0, rect.bottom()));
        draw_view_strip(ui, strip, "TIMELINE");
        let s = self.proj.start_moment();
        let f = self.proj.finish_date().max(s + Duration::days(1));
        let inner = Rect::from_min_max(pos2(strip.right() + 96.0, rect.top() + 18.0), pos2(rect.right() - 96.0, rect.bottom() - 10.0));
        if inner.width() < 50.0 {
            return;
        }
        let span = (f - s).num_minutes().max(1) as f32;
        let x_of = |d: NaiveDateTime| inner.left() + (d - s).num_minutes() as f32 / span * inner.width();
        let bar = Rect::from_min_max(pos2(inner.left(), inner.top() + 4.0), pos2(inner.right(), inner.top() + 30.0));
        p.text(pos2(strip.right() + 10.0, bar.top() + 5.0), Align2::LEFT_CENTER, "Start", FontId::proportional(11.0), th().ink2);
        p.text(pos2(strip.right() + 10.0, bar.top() + 21.0), Align2::LEFT_CENTER, s.format("%a %d %b").to_string(), FontId::proportional(12.0), th().ink);
        p.text(pos2(rect.right() - 10.0, bar.top() + 5.0), Align2::RIGHT_CENTER, "Finish", FontId::proportional(11.0), th().ink2);
        p.text(pos2(rect.right() - 10.0, bar.top() + 21.0), Align2::RIGHT_CENTER, f.format("%a %d %b").to_string(), FontId::proportional(12.0), th().ink);
        let months = (f - s).num_days() / 30;
        let unit = if months > 30 { Unit::Year } else if (f - s).num_days() < 50 { Unit::Week } else { Unit::Month };
        let mut d = unit_start(unit, s.date());
        let mut guard = 0;
        while d <= f.date() && guard < 400 {
            guard += 1;
            let x = x_of(d.and_hms_opt(0, 0, 0).unwrap());
            if x >= inner.left() - 1.0 {
                p.line_segment([pos2(x, rect.top() + 4.0), pos2(x, bar.top())], Stroke::new(1.0, th().line));
                let lbl = match unit {
                    Unit::Year => d.format("%Y").to_string(),
                    Unit::Week => d.format("%b %-d").to_string(),
                    _ => d.format("%b '%y").to_string(),
                };
                p.text(pos2(x + 3.0, rect.top() + 10.0), Align2::LEFT_CENTER, lbl, FontId::proportional(10.5), th().ink2);
            }
            d = unit_next(unit, d);
        }
        p.rect_filled(bar, 2.0, th().chip);
        // soft phase colours, as the Gantt bars use, so the names read in either theme
        let palette = th().phases.map(|c| mix(c, th().surface, if th().dark { 0.62 } else { 0.72 }));
        let tops: Vec<&Task> = self.proj.tasks.iter().filter(|t| t.level == 1 && !t.is_milestone()).collect();
        for (k, t) in tops.iter().enumerate() {
            let x0 = x_of(t.start).max(inner.left());
            let x1 = x_of(t.finish).min(inner.right()).max(x0 + 2.0);
            let r = Rect::from_min_max(pos2(x0, bar.top()), pos2(x1, bar.bottom()));
            p.rect_filled(r, 2.0, palette[k % palette.len()]);
            p.rect_stroke(r, 2.0, Stroke::new(1.0, th().surface), StrokeKind::Inside);
            let tp = p.with_clip_rect(r.shrink(2.0));
            tp.text(pos2(r.left() + 5.0, r.center().y), Align2::LEFT_CENTER, &t.name, FontId::proportional(11.5), th().ink);
        }
        for t in self.proj.tasks.iter().filter(|t| t.is_milestone() && t.level <= 2) {
            diamond(&p, pos2(x_of(t.start), bar.bottom() + 5.0), 4.5, th().summary);
        }
        let tx = x_of(self.today.and_hms_opt(12, 0, 0).unwrap());
        if tx >= inner.left() && tx <= inner.right() {
            p.line_segment([pos2(tx, bar.top() - 3.0), pos2(tx, bar.bottom() + 3.0)], Stroke::new(2.0, th().accent));
        }
        if self.view != View::TaskSheet {
            let origin = self.origin();
            let ppd = self.ppd();
            let a = origin + Duration::minutes((self.scroll_x / ppd * 1440.0) as i64);
            let b = origin + Duration::minutes(((self.scroll_x + self.gantt_w) / ppd * 1440.0) as i64);
            let xa = x_of(a).clamp(inner.left(), inner.right());
            let xb = x_of(b).clamp(inner.left(), inner.right());
            if xb - xa > 2.0 {
                let wr = Rect::from_min_max(pos2(xa, bar.top() - 3.0), pos2(xb, bar.bottom() + 3.0));
                p.rect_stroke(wr, 2.0, Stroke::new(1.5, th().warn), StrokeKind::Outside);
            }
            if resp.clicked() || resp.dragged() {
                if let Some(pp) = resp.interact_pointer_pos() {
                    if pp.x >= inner.left() && pp.x <= inner.right() {
                        let frac = (pp.x - inner.left()) / inner.width();
                        let at = s + Duration::minutes((frac * span) as i64);
                        let x = (at - origin).num_minutes() as f32 / 1440.0 * ppd;
                        self.scroll_x = (x - self.gantt_w / 2.0).max(0.0);
                    }
                }
            }
            resp.on_hover_text("Click or drag to move the Gantt chart to that date");
        }
    }
}

/// A window-less app on plan `p`, for tests.
#[cfg(test)]
pub(crate) fn test_app(p: Project) -> PlanApp {
    test_app_in(&egui::Context::default(), p)
}

/// `test_app` drawing into `ctx` (which gets the app's fonts).
#[cfg(test)]
pub(crate) fn test_app_in(ctx: &egui::Context, p: Project) -> PlanApp {
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let shot = std::env::temp_dir().join("plandeck-test-unused.png");
    // made as for a screenshot, so no update checks start
    let mut app = PlanApp::new(&cc, None, Some(shot));
    app.shot = None;
    app.proj = p;
    app.reset_view_for_project();
    app
}

/// A plan on a 24-hour calendar starting Monday 2026-01-05, with these tasks (name, days).
#[cfg(test)]
pub(crate) fn round_the_clock(tasks: &[(&str, i64)]) -> Project {
    let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 1, 5).unwrap());
    let uid = p.alloc_cal_uid();
    let mut h24 = WorkCalendar::standard(uid);
    h24.name = "24 Hours".into();
    h24.week = std::array::from_fn(|_| Some(vec![(0, 1440)]));
    p.calendars.push(h24);
    p.calendar_uid = uid;
    for &(name, days) in tasks {
        let u = p.alloc_uid();
        p.tasks.push(Task::new(u, name, days * 1440));
    }
    p.schedule();
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 1, day).unwrap()
    }

    #[test]
    fn resizing_on_a_24_hour_calendar_moves_the_finish_by_whole_days() {
        let app = test_app(round_the_clock(&[("Two days", 2)]));
        let t = &app.proj.tasks[0];
        // Mon 00:00 to Wed 00:00: Monday and Tuesday
        assert_eq!(t.start, d(5).and_hms_opt(0, 0, 0).unwrap());
        assert_eq!(finish_day(t.start, t.finish), d(6));
        let (nf, dur) = app.preview_resize(0, 1);
        assert_eq!((finish_day(t.start, nf), dur), (d(7), 3 * 1440));
        let (nf, dur) = app.preview_resize(0, -1);
        assert_eq!((finish_day(t.start, nf), dur), (d(5), 1440));
        assert_eq!(app.preview_resize(0, 0).1, t.duration);
    }

    #[test]
    fn a_started_task_is_not_moved_by_dragging_its_bar() {
        let mut p = Project::sample(d(5));
        p.schedule();
        let i = (0..p.tasks.len()).find(|&i| !p.tasks[i].summary && p.tasks[i].mode == TaskMode::Auto).unwrap();
        p.set_percent(i, 50);
        p.schedule();
        let mut app = test_app(p);
        let (start, undo) = (app.proj.tasks[i].start, app.undo.len());
        app.drop_move(i, 3);
        assert_eq!(app.undo.len(), undo, "no undo step");
        assert_eq!(app.proj.tasks[i].constraint, None, "no hidden constraint");
        assert_eq!(app.proj.tasks[i].start, start);
        assert!(app.status.contains("already started"), "{}", app.status);
        // not started: it moves, with a start-no-earlier-than date
        app.proj.set_percent(i, 0);
        app.proj.tasks[i].actual_start = None;
        app.changed();
        app.drop_move(i, 3);
        assert_eq!(app.undo.len(), undo + 1);
        assert_eq!(app.proj.tasks[i].constraint_type, ConstraintType::Snet);
        assert!(app.proj.tasks[i].start > start);
    }

    #[test]
    fn the_chart_starts_before_the_earliest_task_and_today() {
        let mut app = test_app(round_the_clock(&[("A", 2), ("B", 1)]));
        app.today = d(20);
        assert_eq!(app.origin().date(), d(5) - Duration::days(21));
        // a task that really started two months before the plan
        app.proj.tasks[1].actual_start = Some(d(5).and_hms_opt(0, 0, 0).unwrap() - Duration::days(60));
        app.changed();
        assert_eq!(app.origin().date(), d(5) - Duration::days(81));
        // today long before the plan starts
        app.today = d(5) - Duration::days(100);
        assert_eq!(app.origin().date(), d(5) - Duration::days(121));
    }
}
