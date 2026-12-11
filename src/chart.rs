//! Gantt chart drawing and bar dragging, plus the timeline strip.

use crate::{app::*, gantt::diamond, model::*, modern::{md, rg, sb}, report::finish_day};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use egui::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq)]
enum Unit { Year, Month, Week, Day }

fn ymd(y: i32, m: u32, d: u32) -> NaiveDate { NaiveDate::from_ymd_opt(y, m, d).unwrap() }
fn midnight(d: NaiveDate) -> NaiveDateTime { d.and_hms_opt(0, 0, 0).unwrap() }
fn unit_start(u: Unit, d: NaiveDate) -> NaiveDate { match u { Unit::Year => ymd(d.year(), 1, 1), Unit::Month => ymd(d.year(), d.month(), 1), Unit::Week => week_start(d), Unit::Day => d } }
fn unit_next(u: Unit, d: NaiveDate) -> NaiveDate { match u { Unit::Year => ymd(d.year() + 1, 1, 1), Unit::Month => ymd(d.year() + i32::from(d.month() == 12), if d.month() == 12 { 1 } else { d.month() + 1 }, 1), Unit::Week => d + Duration::days(7), Unit::Day => d + Duration::days(1) } }
fn timescale_ticks(u: Unit, from: NaiveDate, to: NaiveDate, limit: usize) -> impl Iterator<Item = (NaiveDate, NaiveDate)> {
    std::iter::successors(Some(unit_start(u, from)), move |&d| Some(unit_next(u, d))).take(limit).take_while(move |&d| d <= to).map(move |d| (d, unit_next(u, d)))
}
fn tick_label(tier: usize, u: Unit, d: NaiveDate, w: f32) -> String {
    let ch1 = |f: &str| d.format(f).to_string().chars().take(1).collect::<String>();
    match (tier, u) {
        (0, Unit::Week) => d.format("%b %-d, '%y").to_string(),
        (0, Unit::Month) => d.format(if w > 90.0 { "%B %Y" } else { "%b '%y" }).to_string(),
        (0, _) => d.format("%Y").to_string(),
        (1, Unit::Day) => if w >= 34.0 { d.format("%a %-d").to_string() } else { ch1("%a") },
        (1, Unit::Week) => d.format(if w >= 44.0 { "%b %-d" } else { "%-d" }).to_string(),
        _ => if w >= 26.0 { d.format("%b").to_string() } else { ch1("%b") },
    }
}
fn snap_workday(cal: &Cal, mut d: NaiveDate, step: i64) -> NaiveDate { for _ in 0..30 { if cal.is_work_day(d) { break; } d += Duration::days(step); } d }
fn arrow_head(p: &Painter, tip: Pos2, dir: Vec2, color: Color32) {
    let d = dir.normalized(); let n = vec2(-d.y, d.x);
    p.add(Shape::convex_polygon(vec![tip, tip - d * 6.0 + n * 3.5, tip - d * 6.0 - n * 3.5], color, Stroke::NONE));
}
fn pill_label(p: &Painter, pos: Pos2, center_y: bool, text: &str, font: FontId, ink: Color32, fill: Color32, stroke: Stroke, pad: Vec2, rad: f32) {
    let g = p.layout_no_wrap(text.into(), font, ink);
    let tl = if center_y { pos2(pos.x, pos.y - g.size().y / 2.0) } else { pos + pad };
    p.rect(Rect::from_min_size(tl - pad, g.size() + pad * 2.0), rad, fill, stroke, StrokeKind::Inside);
    p.galley(tl, g, ink);
}
fn drag_label(p: &Painter, pos: Pos2, text: &str) { let t = th(); pill_label(p, pos, false, text, FontId::proportional(11.5), t.ink, t.raised, Stroke::new(1.0, t.line_strong), vec2(5.0, 3.0), 6.0); }
fn bar_label(p: &Painter, lc: Pos2, text: &str) { let t = th(); pill_label(p, lc, true, text, rg(11.5), t.ink2, t.surface.gamma_multiply(0.85), Stroke::NONE, vec2(3.0, 1.0), 4.0); }
struct Geo { x0: f32, x1: f32, cy: f32, ms: bool }
fn link_path(kind: LinkType, gp: &Geo, gs: &Geo, down: bool, mid_y: f32) -> (Vec<Pos2>, Vec2) {
    let pad = |g: &Geo| if g.ms { 6.0 } else { 0.0 };
    let ((pfx, psx), (sfx, ssx)) = ((gp.x1 + pad(gp), gp.x0 - pad(gp)), (gs.x1 + pad(gs), gs.x0 - pad(gs)));
    let detour = |a, b, s: f32| (vec![pos2(a, gp.cy), pos2(a + 7.0 * s, gp.cy), pos2(a + 7.0 * s, mid_y), pos2(b - 9.0 * s, mid_y), pos2(b - 9.0 * s, gs.cy), pos2(b - s, gs.cy)], vec2(s, 0.0));
    let side = |a, b, x, s: f32| (vec![pos2(a, gp.cy), pos2(x, gp.cy), pos2(x, gs.cy), pos2(b - s, gs.cy)], vec2(s, 0.0));
    match kind {
        LinkType::FS => {
            let tx = if gs.ms { gs.x0 } else { (ssx + 5.0).min((gs.x0 + gs.x1) / 2.0) };
            if tx >= pfx + 4.0 { let s = if down { 1.0 } else { -1.0 }; (vec![pos2(pfx, gp.cy), pos2(tx, gp.cy), pos2(tx, gs.cy - 7.0 * s)], vec2(0.0, s)) }
            else { detour(pfx, ssx, 1.0) }
        }
        LinkType::SS => side(psx, ssx, psx.min(ssx) - 9.0, 1.0),
        LinkType::FF => side(pfx, sfx, pfx.max(sfx) + 9.0, -1.0),
        LinkType::SF => detour(psx, sfx, -1.0),
    }
}

impl PlanApp {
    pub fn draw_gantt(&mut self, ui: &mut Ui, rect: Rect, vis: &[usize]) {
        let (t, ppd, origin, sx, sy) = (th(), self.ppd(), self.origin(), self.scroll_x, self.scroll_y);
        let x_of = move |dt: NaiveDateTime| rect.left() + (dt - origin).num_minutes() as f32 / 1440.0 * ppd - sx;
        let date_at = move |x: f32| origin + Duration::minutes((((x - rect.left() + sx) / ppd) * 1440.0) as i64);
        let (painter, header) = (ui.painter_at(rect), Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H)));
        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        let (bp, cal, row_y) = (ui.painter_at(body), self.proj.calendar(), move |k: usize| body.top() + k as f32 * ROW_H - sy);
        let (d0, d1) = (date_at(rect.left()).date() - Duration::days(1), date_at(rect.right()).date() + Duration::days(1));
        painter.rect_filled(rect, 0.0, t.surface);
        if ppd >= 3.0 {
            for (d, _) in timescale_ticks(Unit::Day, d0, d1, 10_000).filter(|(d, _)| !cal.is_work_day(*d)) {
                let x0 = x_of(midnight(d)); bp.rect_filled(Rect::from_min_max(pos2(x0, body.top()), pos2(x0 + ppd, body.bottom())), 0.0, t.weekend);
            }
        }
        // timescale header & today marker
        painter.rect_filled(header, 0.0, t.sunken);
        let (top_u, bot_u) = if ppd >= 14.0 { (Unit::Week, Unit::Day) } else if ppd >= 4.0 { (Unit::Month, Unit::Week) } else { (Unit::Year, Unit::Month) };
        for (tier, u) in [(0, top_u), (1, bot_u)] {
            let ty = header.top() + tier as f32 * 20.0;
            for (d, nx) in timescale_ticks(u, d0, d1, 3000) {
                let (xa, xb) = (x_of(midnight(d)), x_of(midnight(nx)));
                let cell = Rect::from_min_max(pos2(xa, ty), pos2(xb, ty + 20.0));
                let (label, hp) = (tick_label(tier, u, d, xb - xa), painter.with_clip_rect(cell.intersect(header)));
                if tier == 0 {
                    hp.text(pos2(xa + 8.0, cell.center().y + 2.0), Align2::LEFT_CENTER, label, sb(12.0), t.ink);
                    painter.line_segment([pos2(xa, ty + 4.0), pos2(xa, ty + 20.0)], Stroke::new(1.0, t.line));
                } else {
                    let is_today = u == Unit::Day && d == self.today;
                    if is_today { hp.rect_filled(Rect::from_center_size(cell.center(), vec2((xb - xa - 4.0).min(46.0), 18.0)), 9.0, t.accent); }
                    let (font, col) = if is_today { (sb(11.0), t.on_accent) } else if u == Unit::Day && !cal.is_work_day(d) { (rg(11.0), t.ink3) } else { (md(11.0), t.ink2) };
                    hp.text(cell.center(), Align2::CENTER_CENTER, label, font, col);
                    if matches!(u, Unit::Week | Unit::Month) { bp.line_segment([pos2(xa, body.top()), pos2(xa, body.bottom())], Stroke::new(1.0, t.line)); }
                }
            }
        }
        painter.line_segment([pos2(rect.left(), header.bottom()), pos2(rect.right(), header.bottom())], Stroke::new(1.0, t.line));
        let tx = x_of(self.today.and_hms_opt(12, 0, 0).unwrap());
        if tx > body.left() && tx < body.right() { bp.line_segment([pos2(tx, body.top()), pos2(tx, body.bottom())], Stroke::new(1.5, t.accent.gamma_multiply(0.7))); bp.circle_filled(pos2(tx, body.top() + 1.0), 4.0, t.accent); }
        // selection & geometry
        let (tracking, crit_on) = (self.view == View::Tracking || self.show_baseline, self.show_critical || self.view == View::Tracking);
        let first_k = ((sy / ROW_H).floor().max(0.0) as usize).min(vis.len());
        let last_k = (((sy + body.height()) / ROW_H).ceil().max(0.0) as usize + 1).clamp(first_k, vis.len());
        let (picked, mut geo) = (self.selected_rows(), HashMap::<u32, (usize, Geo)>::new());
        for (k, &i) in vis.iter().enumerate() {
            let (y, tk) = (row_y(k), &self.proj.tasks[i]);
            if (first_k..last_k).contains(&k) && picked[i] { bp.rect_filled(Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), ROW_H)), 0.0, t.accent_soft); }
            let (ms, x0) = (tk.is_milestone(), x_of(tk.start));
            geo.insert(tk.uid, (k, Geo { x0, x1: if ms { x0 } else { x_of(tk.finish).max(x0 + 2.0) }, cy: y + ROW_H / 2.0 - if tracking && !tk.summary { 3.0 } else { 0.0 }, ms }));
        }
        // links
        let crit_uid: HashSet<u32> = if crit_on { self.proj.tasks.iter().filter(|tk| tk.critical && !tk.summary).map(|tk| tk.uid).collect() } else { HashSet::new() };
        for &i in vis {
            let s = &self.proj.tasks[i];
            let Some((ks, gs)) = geo.get(&s.uid) else { continue };
            for l in &s.preds {
                let Some((kp, gp)) = geo.get(&l.pred) else { continue };
                if row_y(*ks).max(row_y(*kp)) + ROW_H < body.top() || row_y(*ks).min(row_y(*kp)) > body.bottom() { continue; }
                let col = if crit_on && crit_uid.contains(&s.uid) && crit_uid.contains(&l.pred) { t.danger } else { t.link };
                let (pts, dir) = link_path(l.kind, gp, gs, ks > kp, if ks > kp { row_y(*ks) } else { row_y(*ks) + ROW_H });
                let tip = *pts.last().unwrap(); bp.add(Shape::line(pts, Stroke::new(1.0, col))); arrow_head(&bp, tip, dir, col);
            }
        }
        // bars
        let phases = self.phase_colors();
        for (k, &i) in vis.iter().enumerate() {
            let y = row_y(k);
            if y + ROW_H < body.top() || y > body.bottom() { continue; }
            let (tk, g, pc) = (&self.proj.tasks[i], &geo[&self.proj.tasks[i].uid].1, phases[i]);
            let cy = g.cy;
            if let Some((bs, bf)) = (tracking && !tk.summary).then_some(tk.baseline).flatten() {
                let bx0 = x_of(bs);
                if bs == bf { diamond(&bp, pos2(bx0, cy + 10.0), 4.5, t.baseline); }
                else { bp.rect_filled(Rect::from_min_max(pos2(bx0, cy + 8.0), pos2(x_of(bf).max(bx0 + 2.0), cy + 12.0)), 2.0, t.baseline); }
            }
            if tk.summary {
                let (col, r) = (if crit_on && tk.critical { t.danger } else { deepen(pc) }, Rect::from_min_max(pos2(g.x0, cy - 4.0), pos2(g.x1, cy + 3.0)));
                bp.rect_filled(r, 2.0, mix(col, t.surface, 0.6));
                if tk.percent > 0 { bp.rect_filled(Rect::from_min_max(r.min, pos2(g.x0 + (g.x1 - g.x0) * tk.percent as f32 / 100.0, r.bottom())), 2.0, col); }
                for (x, dir) in [(g.x0, 1.0), (g.x1, -1.0)] { bp.add(Shape::convex_polygon(vec![pos2(x, cy - 4.0), pos2(x + 6.0 * dir, cy - 4.0), pos2(x, cy + 7.0)], col, Stroke::NONE)); }
            } else if g.ms {
                diamond(&bp, pos2(g.x0, cy), 9.0, t.surface); diamond(&bp, pos2(g.x0, cy), 7.0, if crit_on && tk.critical { t.danger } else { pc });
                bar_label(&bp, pos2(g.x0 + 13.0, cy), &tk.start.format("%b %-d").to_string());
            } else {
                let ((h, rad), base) = (if tracking { (6.0, 3.0) } else { (9.0, 5.0) }, if tk.mode == TaskMode::Manual { t.manual } else { pc });
                let (r, pw) = (Rect::from_min_max(pos2(g.x0, cy - h), pos2(g.x1, cy + h)), (g.x1 - g.x0) * tk.percent as f32 / 100.0);
                bp.rect_filled(r, rad, mix(base, t.surface, if t.dark { 0.62 } else { 0.72 }));
                if tk.percent > 0 { bp.rect_filled(Rect::from_min_size(r.min, vec2(pw.max(rad * 2.0).min(r.width()), r.height())), rad, base); }
                if crit_on && tk.critical { bp.rect_stroke(r.expand(1.0), rad + 1.0, Stroke::new(1.5, t.danger), StrokeKind::Outside); }
                else if tk.mode == TaskMode::Manual { bp.rect_stroke(r, rad, Stroke::new(1.0, deepen(base)), StrokeKind::Inside); }
                if !tracking && r.width() > 34.0 && (1..100).contains(&tk.percent) {
                    let txt = format!("{}%", tk.percent);
                    if tk.percent >= 40 { bp.with_clip_rect(r).text(pos2(g.x0 + pw - 6.0, cy), Align2::RIGHT_CENTER, txt, sb(10.5), Color32::WHITE); }
                    else if r.width() - pw > 34.0 { bp.with_clip_rect(r).text(pos2(g.x0 + pw + 6.0, cy), Align2::LEFT_CENTER, txt, sb(10.5), deepen(base)); }
                }
                let label = self.proj.resource_names(tk);
                if !label.is_empty() { bar_label(&bp, pos2(g.x1 + 8.0, cy), &label); }
                else if tracking && tk.percent > 0 { bp.text(pos2(g.x1 + 6.0, cy), Align2::LEFT_CENTER, format!("{}%", tk.percent), rg(11.5), t.ink2); }
            }
            if let Some(d) = tk.deadline {
                let (x, col, top) = (x_of(d), if tk.deadline_missed() { t.danger } else { t.success }, cy - 11.0);
                bp.add(Shape::convex_polygon(vec![pos2(x - 4.5, top - 5.0), pos2(x + 4.5, top - 5.0), pos2(x, top + 1.0)], col, Stroke::NONE));
                bp.line_segment([pos2(x, top - 9.0), pos2(x, top - 4.0)], Stroke::new(1.5, col));
            }
        }
        // interaction
        let (resp, tasks) = (ui.interact(body, ui.id().with("gantt_body"), Sense::click_and_drag()), &self.proj.tasks);
        let row_at = |y: f32| { let k = ((y - body.top() + sy) / ROW_H).floor(); (k >= 0.0).then(|| vis.get(k as usize).copied()).flatten() };
        let hit = |pos: Pos2| -> Option<(usize, bool)> {
            let i = row_at(pos.y)?; let (tk, g) = (&tasks[i], &geo.get(&tasks[i].uid)?.1);
            let pad = if g.ms { 7.0 } else { 3.0 };
            (pos.x >= g.x0 - pad && pos.x <= g.x1 + pad).then(|| (i, !g.ms && !tk.summary && (pos.x - g.x1).abs() <= 5.0 && (g.x1 - g.x0) > 8.0))
        };
        let handle_at = |i: usize| -> Option<Pos2> {
            let (tk, k, g) = (&tasks[i], vis.iter().position(|&v| v == i)?, &geo.get(&tasks[i].uid)?.1);
            (!tk.summary).then_some(pos2(g.x1 + if g.ms { 14.0 } else { 11.0 }, row_y(k) + ROW_H / 2.0))
        };
        let hit_handle = |pos: Pos2| row_at(pos.y).and_then(|i| handle_at(i).filter(|c| c.distance(pos) <= 8.0).map(|_| i));
        let (hover, simple) = (resp.hover_pos(), self.simple());
        if let (Some(hp), None) = (hover, &self.drag) {
            let on_handle = hit_handle(hp);
            if let Some(c) = on_handle.or_else(|| hit(hp).map(|h| h.0)).and_then(handle_at) {
                let (lp, rad) = (ui.painter().clone().with_layer_id(LayerId::new(Order::Middle, Id::new("link_handle"))).with_clip_rect(body), if on_handle.is_some() { 6.5 } else { 5.0 });
                lp.circle_filled(c, rad, t.surface); lp.circle_stroke(c, rad, Stroke::new(2.0, t.accent));
                if on_handle.is_some() { lp.circle_filled(c, 2.5, t.accent); }
            }
            if let Some(i) = on_handle {
                ui.ctx().set_cursor_icon(CursorIcon::Alias); let name = tasks[i].name.clone();
                egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), Id::new("bartip"), PopupAnchor::Pointer).show(|ui| {
                    ui.label(RichText::new("Link to another task").strong()); ui.label(format!("Drag this dot onto another bar: that task will come after \"{name}\"."));
                });
            } else if let Some((i, edge)) = hit(hp) {
                let tk = &tasks[i];
                if !tk.summary { ui.ctx().set_cursor_icon(if edge { CursorIcon::ResizeHorizontal } else { CursorIcon::Grab }); }
                let (fin, pct) = (finish_day(tk.start, tk.finish), |l: &str| if tk.percent > 0 { format!("\n{}% {l}", tk.percent) } else { String::new() });
                let tip = if simple {
                    let fd = |d| crate::easy::friendly_date(d, self.today);
                    let span = if tk.is_milestone() { fd(tk.start.date()) } else { format!("{} → {}  ({})", fd(tk.start.date()), fd(fin), self.proj.fmt_dur(tk.duration)) };
                    format!("{}\n{}{}", tk.name, span, pct("done"))
                } else { format!("{}\nStart:  {}\nFinish: {}\nDuration: {}{}", tk.name, fmt_date(tk.start), fmt_date_short(fin), self.proj.fmt_dur(tk.duration), pct("complete")) };
                let (summary, why) = (tk.summary, self.why_dates(i));
                egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), Id::new("bartip"), PopupAnchor::Pointer).show(|ui| {
                    ui.set_max_width(340.0); ui.label(tip);
                    if !why.is_empty() { ui.add_space(2.0); ui.label(RichText::new("Why these dates?").size(11.5).strong().color(t.ink2)); for line in &why { ui.label(RichText::new(line).size(11.5).color(t.ink2)); } }
                    if !summary { ui.add_space(2.0); ui.label(RichText::new("Drag to move · drag the right end to make it longer\nDrag the dot at its end onto another bar to link them").size(11.0).color(t.ink3)); }
                });
            }
        }
        let meta_id = Id::new("bar_drag_meta");
        let new_drag = resp.drag_started().then(|| ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos())).flatten().and_then(|p| {
            hit_handle(p).map(|i| BarDrag { row: i, kind: DragKind::Link, origin: handle_at(i).unwrap_or(p), cur: p })
                .or_else(|| hit(p).filter(|&(i, _)| !tasks[i].summary).map(|(i, e)| BarDrag { row: i, kind: if e { DragKind::Resize } else { DragKind::Move }, origin: p, cur: p }))
        });
        if resp.drag_started() || !(resp.dragged() || resp.drag_stopped()) { self.drag = None; }
        if let Some(d) = new_drag {
            (self.sel, self.anchor) = (vec![d.row], Some(d.row));
            ui.ctx().data_mut(|m| m.insert_temp(meta_id, (tasks[d.row].uid, d.kind == DragKind::Move)));
            self.drag = Some(d);
        }
        let (drag_uid, from_move) = ui.ctx().data(|m| m.get_temp::<(u32, bool)>(meta_id)).unwrap_or((0, false));
        if let Some(d) = &mut self.drag { match tasks.iter().position(|tk| tk.uid == drag_uid).filter(|&i| !tasks[i].summary && geo.contains_key(&drag_uid)) { Some(i) => d.row = i, None => self.drag = None } }
        let drop_target = self.drag.as_ref().and_then(|d| hit(d.cur).map(|h| h.0).filter(|&j| j != d.row));
        if let Some(d) = &mut self.drag {
            if let Some(p) = resp.interact_pointer_pos().or(hover) {
                d.cur = p; if from_move && d.kind != DragKind::Resize { d.kind = if (p.y - d.origin.y).abs() > ROW_H * 0.9 { DragKind::Link } else { DragKind::Move }; }
            }
            ui.ctx().set_cursor_icon(match d.kind { DragKind::Resize => CursorIcon::ResizeHorizontal, DragKind::Move => CursorIcon::Grabbing, DragKind::Link => CursorIcon::Alias });
        }
        if let Some(d) = self.drag.clone() {
            let (days, cy) = (((d.cur.x - d.origin.x) / ppd).round() as i64, row_y(vis.iter().position(|&v| v == d.row).unwrap_or(0)) + ROW_H / 2.0);
            match d.kind {
                DragKind::Move if self.proj.tasks[d.row].actual_start.is_some() => drag_label(&bp, d.cur + vec2(12.0, 4.0), "Already started – it stays where it started\nDrag up or down onto a bar to link it"),
                DragKind::Move | DragKind::Resize => {
                    let (xs, xf, txt) = if d.kind == DragKind::Move {
                        let (ns, nf) = self.preview_move(d.row, days); (x_of(ns), x_of(nf), format!("Start: {}\nFinish: {}", fmt_date(ns), fmt_date_short(finish_day(ns, nf))))
                    } else {
                        let ((nf, dur), st) = (self.preview_resize(d.row, days), self.proj.tasks[d.row].start); (x_of(st), x_of(nf), format!("Finish: {}\nDuration: {}", fmt_date_short(finish_day(st, nf)), self.proj.fmt_dur(dur)))
                    };
                    let r = Rect::from_min_max(pos2(xs, cy - 7.0), pos2(xf.max(xs + 2.0), cy + 7.0));
                    bp.rect_stroke(r, 1.0, Stroke::new(1.5, t.ink), StrokeKind::Outside); drag_label(&bp, r.right_top() + vec2(8.0, -16.0), &txt);
                }
                DragKind::Link => {
                    if let Some((kj, (_, g))) = drop_target.and_then(|j| Some((vis.iter().position(|&v| v == j)?, geo.get(&self.proj.tasks[j].uid)?))) {
                        let cyj = row_y(kj) + ROW_H / 2.0;
                        bp.rect_stroke(Rect::from_min_max(pos2(g.x0 - 4.0, cyj - 11.0), pos2(g.x1.max(g.x0 + 8.0) + 4.0, cyj + 11.0)), 6.0, Stroke::new(2.0, t.accent), StrokeKind::Outside);
                    }
                    bp.circle_filled(d.origin, 4.0, t.accent); bp.extend(Shape::dashed_line(&[d.origin, d.cur], Stroke::new(1.5, t.link), 4.0, 3.0));
                    let name = &self.proj.tasks[d.row].name;
                    let txt = match (drop_target, simple) { (Some(j), true) => format!("\"{}\" will come after\n\"{}\"", self.proj.tasks[j].name, name), (Some(j), false) => format!("Finish-to-Start link\nFrom: {}\nTo: {}", name, self.proj.tasks[j].name), (None, _) => format!("Link from: {}\nDrop on another task's bar", name) };
                    drag_label(&bp, d.cur + vec2(12.0, 4.0), &txt);
                }
            }
        }
        if let Some(d) = resp.drag_stopped().then(|| self.drag.take()).flatten() {
            let days = ((d.cur.x - d.origin.x) / ppd).round() as i64;
            match d.kind {
                DragKind::Move if days != 0 => self.drop_move(d.row, days),
                DragKind::Resize if days != 0 => { let (_, dur) = self.preview_resize(d.row, days); if dur != self.proj.tasks[d.row].duration { self.checkpoint(); self.proj.set_duration(d.row, dur); self.changed(); } }
                DragKind::Link => if let Some(j) = drop_target {
                    let (pu, su) = (self.proj.tasks[d.row].uid, self.proj.tasks[j].uid);
                    if self.proj.tasks[j].preds.iter().any(|l| l.pred == pu) { self.status = "Those tasks are already linked.".into(); }
                    else if self.proj.creates_cycle(pu, su) { self.status = "That link would create a loop, so it wasn't added.".into(); }
                    else { self.checkpoint(); self.proj.tasks[j].preds.push(crate::model::Link { pred: pu, kind: LinkType::FS, lag: 0 }); self.changed(); self.status = format!("Linked '{}' → '{}'", self.proj.tasks[d.row].name, self.proj.tasks[j].name); }
                } else { self.status = "Nothing linked – drop on another task's bar to link them.".into(); },
                _ => {}
            }
        }
        if let Some(i) = (resp.clicked() || resp.double_clicked()).then(|| resp.interact_pointer_pos()).flatten().and_then(|p| row_at(p.y)) {
            self.sel = vec![i]; if resp.clicked() { self.anchor = Some(i); } if resp.double_clicked() { self.actions.push(Action::TaskInfo); }
        }
    }

    fn drop_move(&mut self, row: usize, days: i64) {
        if self.proj.tasks[row].actual_start.is_some() { self.status = format!("'{}' has already started, so it stays where it started. To change when it started, edit its actual start in Task Information.", self.proj.tasks[row].name); return; }
        let (ns, _) = self.preview_move(row, days);
        self.checkpoint(); self.proj.set_start(row, ns); self.changed();
        self.status = format!("Moved '{}' – it {} {}", self.proj.tasks[row].name, if self.proj.tasks[row].mode == TaskMode::Manual { "starts" } else { "starts no earlier than" }, fmt_date(ns));
    }
    fn preview_move(&self, row: usize, days: i64) -> (NaiveDateTime, NaiveDateTime) {
        let (tk, cal) = (&self.proj.tasks[row], self.proj.task_calendar(&self.proj.tasks[row]));
        let ns = cal.day_start(snap_workday(&cal, tk.start.date() + Duration::days(days), if days >= 0 { 1 } else { -1 }));
        (ns, if tk.duration == 0 { ns } else { cal.add(ns, tk.duration) })
    }
    fn preview_resize(&self, row: usize, days: i64) -> (NaiveDateTime, i64) {
        let (tk, cal) = (&self.proj.tasks[row], self.proj.task_calendar(&self.proj.tasks[row]));
        let dur = cal.work_between(tk.start, cal.day_end(snap_workday(&cal, finish_day(tk.start, tk.finish) + Duration::days(days), -1))).max(cal.day_minutes(tk.start.date()).max(60));
        (cal.add(tk.start, dur), dur)
    }

    pub fn timeline(&mut self, ui: &mut Ui) {
        let (t, rect) = (th(), ui.available_rect_before_wrap());
        let (resp, p, left) = (ui.allocate_rect(rect, Sense::click_and_drag()), ui.painter_at(rect), rect.left() + 22.0);
        p.rect_filled(rect, 0.0, t.surface); p.line_segment([rect.left_bottom() - vec2(0.0, 1.0), rect.right_bottom() - vec2(0.0, 1.0)], Stroke::new(1.0, t.line));
        let (s, f) = (self.proj.start_moment(), self.proj.finish_date().max(self.proj.start_moment() + Duration::days(1)));
        let inner = Rect::from_min_max(pos2(left + 96.0, rect.top() + 18.0), pos2(rect.right() - 96.0, rect.bottom() - 10.0));
        if inner.width() < 50.0 { return; }
        let (span, bar) = ((f - s).num_minutes().max(1) as f32, Rect::from_min_max(pos2(inner.left(), inner.top() + 4.0), pos2(inner.right(), inner.top() + 30.0)));
        let x_of = |d: NaiveDateTime| inner.left() + (d - s).num_minutes() as f32 / span * inner.width();
        for (x, align, hdr, dt) in [(left + 10.0, Align2::LEFT_CENTER, "Start", s), (rect.right() - 10.0, Align2::RIGHT_CENTER, "Finish", f)] {
            p.text(pos2(x, bar.top() + 5.0), align, hdr, FontId::proportional(11.0), t.ink2);
            p.text(pos2(x, bar.top() + 21.0), align, dt.format("%a %d %b").to_string(), FontId::proportional(12.0), t.ink);
        }
        let unit = if (f - s).num_days() / 30 > 30 { Unit::Year } else if (f - s).num_days() < 50 { Unit::Week } else { Unit::Month };
        let fmt = match unit { Unit::Year => "%Y", Unit::Week => "%b %-d", _ => "%b '%y" };
        for (d, _) in timescale_ticks(unit, s.date(), f.date(), 400) {
            let x = x_of(midnight(d));
            if x >= inner.left() - 1.0 { p.line_segment([pos2(x, rect.top() + 4.0), pos2(x, bar.top())], Stroke::new(1.0, t.line)); p.text(pos2(x + 3.0, rect.top() + 10.0), Align2::LEFT_CENTER, d.format(fmt).to_string(), FontId::proportional(10.5), t.ink2); }
        }
        p.rect_filled(bar, 2.0, t.chip);
        let palette = t.phases.map(|c| mix(c, t.surface, if t.dark { 0.62 } else { 0.72 }));
        for (k, tk) in self.proj.tasks.iter().filter(|tk| tk.level == 1 && !tk.is_milestone()).enumerate() {
            let x0 = x_of(tk.start).max(inner.left());
            let r = Rect::from_min_max(pos2(x0, bar.top()), pos2(x_of(tk.finish).min(inner.right()).max(x0 + 2.0), bar.bottom()));
            p.rect(r, 2.0, palette[k % palette.len()], Stroke::new(1.0, t.surface), StrokeKind::Inside);
            p.with_clip_rect(r.shrink(2.0)).text(pos2(r.left() + 5.0, r.center().y), Align2::LEFT_CENTER, &tk.name, FontId::proportional(11.5), t.ink);
        }
        for tk in self.proj.tasks.iter().filter(|tk| tk.is_milestone() && tk.level <= 2) { diamond(&p, pos2(x_of(tk.start), bar.bottom() + 5.0), 4.5, t.summary); }
        let tx = x_of(self.today.and_hms_opt(12, 0, 0).unwrap());
        if (inner.left()..=inner.right()).contains(&tx) { p.line_segment([pos2(tx, bar.top() - 3.0), pos2(tx, bar.bottom() + 3.0)], Stroke::new(2.0, t.accent)); }
        if self.view != View::TaskSheet {
            let (origin, ppd) = (self.origin(), self.ppd());
            let (xa, xb) = (x_of(origin + Duration::minutes((self.scroll_x / ppd * 1440.0) as i64)).clamp(inner.left(), inner.right()), x_of(origin + Duration::minutes(((self.scroll_x + self.gantt_w) / ppd * 1440.0) as i64)).clamp(inner.left(), inner.right()));
            if xb - xa > 2.0 { p.rect_stroke(Rect::from_min_max(pos2(xa, bar.top() - 3.0), pos2(xb, bar.bottom() + 3.0)), 2.0, Stroke::new(1.5, t.warn), StrokeKind::Outside); }
            if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some_and(|pp| (inner.left()..=inner.right()).contains(&pp.x)) {
                let at = s + Duration::minutes(((resp.interact_pointer_pos().unwrap().x - inner.left()) / inner.width() * span) as i64);
                self.scroll_x = ((at - origin).num_minutes() as f32 / 1440.0 * ppd - self.gantt_w / 2.0).max(0.0);
            }
            resp.on_hover_text("Click or drag to move the Gantt chart to that date");
        }
    }
}

#[cfg(test)] pub(crate) fn test_app(p: Project) -> PlanApp { test_app_in(&egui::Context::default(), p) }
#[cfg(test)] pub(crate) fn test_app_in(ctx: &egui::Context, p: Project) -> PlanApp {
    let mut app = PlanApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()), None, Some(std::env::temp_dir().join("plandeck-test-unused.png")));
    (app.shot, app.proj) = (None, p); app.reset_view_for_project(); app
}
#[cfg(test)] pub(crate) fn round_the_clock(tasks: &[(&str, i64)]) -> Project {
    let mut p = Project::new_blank(ymd(2026, 1, 5));
    let uid = p.alloc_cal_uid(); let mut h24 = WorkCalendar::standard(uid);
    (h24.name, h24.week) = ("24 Hours".into(), std::array::from_fn(|_| Some(vec![(0, 1440)])));
    p.calendars.push(h24); p.calendar_uid = uid;
    for &(name, days) in tasks { let u = p.alloc_uid(); p.tasks.push(Task::new(u, name, days * 1440)); }
    p.schedule(); p
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(day: u32) -> NaiveDate { ymd(2026, 1, day) }
    #[test] fn resizing_on_a_24_hour_calendar_moves_the_finish_by_whole_days() {
        let app = test_app(round_the_clock(&[("Two days", 2)]));
        let tk = &app.proj.tasks[0];
        assert_eq!((tk.start, finish_day(tk.start, tk.finish)), (midnight(d(5)), d(6)));
        for (delta, exp_day, exp_dur) in [(1, d(7), 3 * 1440), (-1, d(5), 1440), (0, d(6), tk.duration)] {
            let (nf, dur) = app.preview_resize(0, delta); assert_eq!((finish_day(tk.start, nf), dur), (exp_day, exp_dur));
        }
    }
    #[test] fn a_started_task_is_not_moved_by_dragging_its_bar() {
        let mut p = Project::sample(d(5)); p.schedule();
        let i = (0..p.tasks.len()).find(|&i| !p.tasks[i].summary && p.tasks[i].mode == TaskMode::Auto).unwrap();
        p.set_percent(i, 50); p.schedule();
        let mut app = test_app(p); let (start, undo) = (app.proj.tasks[i].start, app.undo.len());
        app.drop_move(i, 3);
        assert_eq!((app.undo.len(), app.proj.tasks[i].constraint, app.proj.tasks[i].start), (undo, None, start));
        assert!(app.status.contains("already started"), "{}", app.status);
        app.proj.set_percent(i, 0); app.proj.tasks[i].actual_start = None; app.changed();
        app.drop_move(i, 3);
        assert_eq!((app.undo.len(), app.proj.tasks[i].constraint_type), (undo + 1, ConstraintType::Snet));
        assert!(app.proj.tasks[i].start > start);
    }
    #[test] fn the_chart_starts_before_the_earliest_task_and_today() {
        let mut app = test_app(round_the_clock(&[("A", 2), ("B", 1)]));
        app.today = d(20); assert_eq!(app.origin().date(), d(5) - Duration::days(21));
        app.proj.tasks[1].actual_start = Some(midnight(d(5)) - Duration::days(60)); app.changed();
        assert_eq!(app.origin().date(), d(5) - Duration::days(81));
        app.today = d(5) - Duration::days(100); assert_eq!(app.origin().date(), d(5) - Duration::days(121));
    }
}
