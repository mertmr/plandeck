#![allow(clippy::too_many_arguments)]
//! Window chrome: sidebar, top bar, toolbar, summary cards, command palette, menus, toasts, and shared drawing helpers.

use crate::{app::*, icons::{draw as icon, Icon}, model::*, theme::ThemeMode};
use chrono::{Datelike, NaiveDateTime};
use egui::{text::{LayoutJob, TextWrapping}, *};
use std::sync::Arc;

pub const SIDEBAR_W: f32 = 236.0;
pub const SIDEBAR_MIN: f32 = if cfg!(target_os = "macos") { 76.0 } else { 64.0 };
pub const TOPBAR_H: f32 = 72.0;
pub const TOPBAR_H_COMPACT: f32 = 64.0;
pub const COMPACT_W: f32 = 700.0;
pub const COMPACT_H: f32 = 500.0;
pub const TOOLBAR_H: f32 = 52.0;
pub const SUMMARY_H: f32 = 104.0;
pub const PAD: f32 = 16.0;
pub const CARD_R: f32 = 12.0;
pub const TITLEBAR_INSET: f32 = if cfg!(target_os = "macos") { 14.0 } else { 0.0 };
pub const BTN_FONT: f32 = 13.5;
pub const TOOLBAR_FONT: f32 = 15.0;

pub fn window_drag_area(ui: &Ui, rect: Rect, id: &str) {
    if !cfg!(target_os = "macos") { return; }
    let r = ui.interact(rect, Id::new(("window_drag", id)), Sense::click_and_drag());
    if r.drag_started_by(PointerButton::Primary) { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
    if r.double_clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false)))); }
}

/// Shortcut labels are written the macOS way ("⇧⌘S"); on Windows/Linux they read "Ctrl+Shift+S".
pub fn keys(s: &str) -> String { if cfg!(target_os = "macos") || crate::storage::on_mac() { s.to_string() } else { keys_for_pc(s) } }

fn keys_for_pc(s: &str) -> String {
    let (mut out, mut c, mut a, mut sh) = (String::new(), false, false, false);
    for ch in s.chars() {
        match ch {
            '⌘' | '⌃' => c = true, '⌥' => a = true, '⇧' => sh = true,
            _ => { for (on, n) in [(c, "Ctrl+"), (a, "Alt+"), (sh, "Shift+")] { if on { out.push_str(n); } } (c, a, sh) = (false, false, false); out.push(ch); }
        }
    }
    out
}

// --- Fonts, text, people & drawing helpers ---

pub fn install_fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    for (n, b) in [("inter", crate::pdf::REGULAR_TTF), ("inter-md", crate::pdf::MEDIUM_TTF), ("inter-sb", crate::pdf::BOLD_TTF), ("inter-display", crate::pdf::DISPLAY_TTF)] { f.font_data.insert(n.into(), Arc::new(FontData::from_static(b))); }
    let rest = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (fam, first) in [(FontFamily::Proportional, "inter"), (FontFamily::Name("medium".into()), "inter-md"), (FontFamily::Name("semibold".into()), "inter-sb"), (FontFamily::Name("display".into()), "inter-display")] {
        f.families.insert(fam, std::iter::once(first.to_string()).chain(rest.iter().cloned()).collect());
    }
    let mono = f.families.entry(FontFamily::Monospace).or_default();
    if mono.is_empty() { mono.push("inter".into()); }
    ctx.set_fonts(f);
}

pub fn sb(size: f32) -> FontId { FontId::new(size, FontFamily::Name("semibold".into())) }
pub fn md(size: f32) -> FontId { FontId::new(size, FontFamily::Name("medium".into())) }
pub fn display(size: f32) -> FontId { FontId::new(size, FontFamily::Name("display".into())) }
pub fn rg(size: f32) -> FontId { FontId::proportional(size) }

pub fn trunc(p: &Painter, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(max_w.max(4.0));
    p.layout_job(job)
}
pub fn put(p: &Painter, lc: Pos2, g: Arc<Galley>, color: Color32) -> f32 { let w = g.size().x; p.galley(pos2(lc.x, lc.y - g.size().y / 2.0), g, color); w }
pub fn caps(p: &Painter, pos: Pos2, text: &str, color: Color32) {
    let mut job = LayoutJob::default();
    for ch in text.chars() { job.append(&ch.to_string(), 0.0, TextFormat { font_id: sb(10.5), color, extra_letter_spacing: 0.9, ..Default::default() }); }
    put(p, pos, p.layout_job(job), color);
}
pub fn initials_of(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut s = String::new();
    if let Some(w) = words.first() { s.extend(w.chars().next()); }
    if words.len() > 1 { s.extend(words.last().unwrap().chars().next()); }
    s.to_uppercase()
}
pub fn avatar_color(name: &str) -> Color32 {
    let base = phase((name.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619)) % 8) as usize);
    if th().dark { mix(base, Color32::BLACK, 0.15) } else { base }
}
pub fn avatar(p: &Painter, c: Pos2, r: f32, name: &str) {
    p.circle_filled(c, r + 1.5, th().surface); p.circle_filled(c, r, avatar_color(name));
    p.text(c + vec2(0.0, 0.3), Align2::CENTER_CENTER, initials_of(name), sb(r * 0.74), Color32::WHITE);
}
pub fn people_tip(ctx: &Context, anchor: Pos2, anchor_r: f32, names: &[String]) {
    if names.is_empty() { return; }
    let (p, bg, fg, list) = (ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("people_tip"))), th().ink, th().surface, names.len() > 1);
    let (px, py, lh, ar, arrow) = (12.0, 7.0, 26.0, 9.0, 6.0);
    let gs: Vec<_> = names.iter().map(|n| p.layout_no_wrap(n.clone(), md(13.5), fg)).collect();
    let (tw, tx) = (gs.iter().map(|g| g.size().x).fold(0.0, f32::max), if list { ar * 2.0 + 8.0 } else { 0.0 });
    let sz = vec2(px * 2.0 + tx + tw, py * 2.0 + if list { lh * names.len() as f32 } else { gs[0].size().y });
    let screen = ctx.content_rect().shrink(6.0);
    let mut card = Rect::from_min_size(pos2(anchor.x - sz.x / 2.0, anchor.y - anchor_r - arrow - 4.0 - sz.y), sz);
    let below = card.top() < screen.top();
    if below { card = card.translate(vec2(0.0, sz.y + (anchor_r + arrow + 4.0) * 2.0)); }
    card = card.translate(vec2((screen.left() - card.left()).max(0.0) + (screen.right() - card.right()).min(0.0), 0.0));
    shadow(&p, card, 8.0, 18, 4); p.rect_filled(card, 8.0, bg);
    let (ax, (by, ty)) = (anchor.x.clamp(card.left() + 12.0, card.right() - 12.0), if below { (card.top(), card.top() - arrow) } else { (card.bottom(), card.bottom() + arrow) });
    p.add(Shape::convex_polygon(vec![pos2(ax - arrow, by), pos2(ax + arrow, by), pos2(ax, ty)], bg, Stroke::NONE));
    for (k, (g, name)) in gs.into_iter().zip(names).enumerate() {
        let cy = if list { card.top() + py + lh * (k as f32 + 0.5) } else { card.center().y };
        if list { let c = pos2(card.left() + px + ar, cy); p.circle_filled(c, ar, avatar_color(name)); p.text(c + vec2(0.0, 0.3), Align2::CENTER_CENTER, initials_of(name), sb(ar * 0.74), Color32::WHITE); }
        put(&p, pos2(card.left() + px + tx, cy), g, fg);
    }
}

pub fn chevron_down(p: &Painter, c: Pos2, s: f32, col: Color32) { p.add(Shape::line(vec![pos2(c.x - s, c.y - s * 0.5), pos2(c.x, c.y + s * 0.5), pos2(c.x + s, c.y - s * 0.5)], Stroke::new(1.5, col))); }
pub fn chevron_right(p: &Painter, c: Pos2, s: f32, col: Color32) { p.add(Shape::line(vec![pos2(c.x - s * 0.5, c.y - s), pos2(c.x + s * 0.5, c.y), pos2(c.x - s * 0.5, c.y + s)], Stroke::new(1.5, col))); }
pub fn check_mark(p: &Painter, c: Pos2, s: f32, stroke: Stroke) { p.add(Shape::line(vec![pos2(c.x - s, c.y), pos2(c.x - s * 0.3, c.y + s * 0.7), pos2(c.x + s, c.y - s * 0.65)], stroke)); }

pub fn ring(p: &Painter, c: Pos2, r: f32, w: f32, frac: f32, color: Color32) {
    p.circle_stroke(c, r, Stroke::new(w, th().line));
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.0 { return; }
    let n = (64.0 * frac).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=n).map(|k| { let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac * k as f32 / n as f32; pos2(c.x + r * a.cos(), c.y + r * a.sin()) }).collect();
    let (a, b) = (pts[0], *pts.last().unwrap());
    p.add(Shape::line(pts, Stroke::new(w, color))); p.circle_filled(a, w / 2.0, color); p.circle_filled(b, w / 2.0, color);
}
pub fn shadow(p: &Painter, r: Rect, radius: f32, blur: u8, y: i8) { p.add(epaint::Shadow { offset: [0, y], blur, spread: 0, color: th().shadow }.as_shape(r, CornerRadius::same(radius as u8))); }
pub fn pill(p: &Painter, lc: Pos2, text: &str, font: FontId, fill: Color32, ink: Color32) -> Rect {
    let g = p.layout_no_wrap(text.to_string(), font, ink);
    let r = Rect::from_min_size(pos2(lc.x, lc.y - 11.0), vec2(g.size().x + 16.0, 22.0));
    p.rect_filled(r, 11.0, fill); put(p, pos2(r.left() + 8.0, lc.y), g, ink); r
}
pub fn mask_corners(p: &Painter, r: Rect, rad: f32, bg: Color32) {
    let mut mesh = epaint::Mesh::default();
    for (corner, c, a0) in [(r.left_top(), pos2(r.left() + rad, r.top() + rad), std::f32::consts::PI), (r.right_top(), pos2(r.right() - rad, r.top() + rad), std::f32::consts::PI * 1.5), (r.right_bottom(), pos2(r.right() - rad, r.bottom() - rad), 0.0), (r.left_bottom(), pos2(r.left() + rad, r.bottom() - rad), std::f32::consts::FRAC_PI_2)] {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, bg);
        for k in 0..=8 { let a = a0 + std::f32::consts::FRAC_PI_2 * k as f32 / 8.0; mesh.colored_vertex(pos2(c.x + rad * a.cos(), c.y + rad * a.sin()), bg); }
        for k in 0..8 { mesh.add_triangle(base, base + 1 + k, base + 2 + k); }
    }
    p.add(Shape::mesh(mesh));
}
fn toggle_switch(p: &Painter, center: Pos2, on: bool) {
    let sw = Rect::from_center_size(center, vec2(28.0, 16.0));
    p.rect_filled(sw, 8.0, if on { th().accent } else { th().line_strong });
    p.circle_filled(pos2(if on { sw.right() - 8.0 } else { sw.left() + 8.0 }, sw.center().y), 6.0, Color32::WHITE);
}
fn progress_bar(p: &Painter, r: Rect, frac: f32, bg: Color32, fg: Color32, min_w: f32, show_zero: bool) {
    let rad = r.height() * 0.5;
    p.rect_filled(r, rad, bg);
    if show_zero || frac > 0.0 { p.rect_filled(Rect::from_min_size(r.min, vec2((r.width() * frac).max(min_w), r.height())), rad, fg); }
}
fn avatar_stack(p: &Painter, mut x: f32, y: f32, resources: &[Resource], max: usize) -> f32 {
    for res in resources.iter().take(max) { avatar(p, pos2(x, y), 10.0, &res.name); x += 17.0; }
    if resources.len() > max { p.circle_filled(pos2(x, y), 11.5, th().surface); p.circle_filled(pos2(x, y), 10.0, th().chip); p.text(pos2(x, y), Align2::CENTER_CENTER, format!("+{}", resources.len() - max), sb(9.0), th().ink2); x += 17.0; }
    x
}
fn keycap(p: &Painter, r: Rect, g: Arc<Galley>, fill: Color32, ink: Color32, rad: f32) { p.rect(r, rad, fill, Stroke::new(1.0, th().line), StrokeKind::Inside); p.galley(r.center() - g.size() / 2.0, g, ink); }
fn fade_edge(p: &Painter, rect: Rect, color: Color32, vertical: bool, from_start: bool, steps: usize, quad: bool) {
    for k in 0..steps {
        let a = if quad { ((k + 1) as f32 / steps as f32).powi(2) } else { k as f32 / steps as f32 };
        let strip = if vertical { let y0 = rect.top() + rect.height() * k as f32 / steps as f32; Rect::from_min_max(pos2(rect.left(), y0), pos2(rect.right(), y0 + rect.height() / steps as f32 + 0.5)) }
            else { Rect::from_min_max(pos2(rect.left() + rect.width() * k as f32 / steps as f32, rect.top()), pos2(rect.left() + rect.width() * (k + 1) as f32 / steps as f32, rect.bottom())) };
        p.rect_filled(strip, 0.0, color.gamma_multiply(if from_start { 1.0 - a } else { a }));
    }
}
fn floating_frame(rad: f32, margin: i8, y: i8, blur: u8, alpha: (u8, u8)) -> Frame {
    let t = th();
    let f = Frame::NONE.fill(t.raised).stroke(Stroke::new(1.0, t.line)).corner_radius(rad).shadow(epaint::Shadow { offset: [0, y], blur, spread: 0, color: Color32::from_black_alpha(if t.dark { alpha.0 } else { alpha.1 }) });
    if margin > 0 { f.inner_margin(Margin::same(margin)) } else { f }
}
fn logo(p: &Painter, c: Pos2, s: f32) {
    let (r, k) = (Rect::from_center_size(c, vec2(s, s)), s / 30.0);
    p.rect_filled(r, s * 0.28, th().accent);
    for (x0, y, w, a) in [(6.0, 7.5, 12.0, 255), (10.0, 12.8, 13.0, 215), (14.0, 18.1, 10.0, 170)] { p.rect_filled(Rect::from_min_size(pos2(r.left() + x0 * k, r.top() + y * k), vec2(w * k, 4.6 * k)), 2.3 * k, Color32::from_white_alpha(a)); }
}

// --- Buttons & Row layout ---

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Btn { Primary, Soft, Ghost, Outline }

pub fn button_width_sized(p: &Painter, icon: Option<Icon>, label: &str, h: f32, size: f32) -> f32 {
    if label.is_empty() { return h; }
    let k = size / BTN_FONT;
    p.layout_no_wrap(label.to_string(), md(size), Color32::WHITE).size().x + if icon.is_some() { 46.0 * k } else { 24.0 * k }
}
pub fn draw_button(ui: &mut Ui, rect: Rect, id: Id, kind: Btn, ic: Option<Icon>, label: &str, enabled: bool, active: bool) -> Response { draw_button_sized(ui, rect, id, kind, ic, label, enabled, active, BTN_FONT) }
pub fn draw_button_sized(ui: &mut Ui, rect: Rect, id: Id, kind: Btn, ic: Option<Icon>, label: &str, enabled: bool, active: bool, size: f32) -> Response {
    let (k, t, resp) = (size / BTN_FONT, th(), ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() }));
    let (p, hov) = (ui.painter(), enabled && resp.hovered());
    let down = hov && resp.is_pointer_button_down_on();
    let (fill, ink, stroke) = match kind {
        Btn::Primary => (if !enabled { mix(t.accent, t.surface, 0.55) } else if down { deepen(t.accent) } else if hov { t.accent_hover } else { t.accent }, t.on_accent, Stroke::NONE),
        Btn::Soft => (if hov { mix(t.accent_soft, t.accent, 0.12) } else { t.accent_soft }, t.accent_ink, Stroke::NONE),
        Btn::Ghost => (if active { t.accent_soft } else if hov { t.hover } else { Color32::TRANSPARENT }, if active { t.accent_ink } else { t.ink2 }, Stroke::NONE),
        Btn::Outline => (if hov { t.hover } else { t.surface }, t.ink, Stroke::new(1.0, if hov { t.line_strong } else { t.line })),
    };
    let ink = if enabled { ink } else { mix(ink, t.surface, 0.55) };
    if kind == Btn::Primary && enabled { shadow(p, rect, 8.0, 6, 1); }
    p.rect(rect, 8.0, fill, stroke, StrokeKind::Inside);
    let hover_ink = if hov && kind == Btn::Ghost && !active { t.ink } else { ink };
    if label.is_empty() { if let Some(i) = ic { icon(p, i, rect.center(), 16.0 * k, hover_ink); } } else {
        let mut x = rect.left() + 12.0 * k;
        if let Some(i) = ic { icon(p, i, pos2(x + 7.0 * k, rect.center().y), 15.0 * k, hover_ink); x += 22.0 * k; }
        p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, md(size), hover_ink);
    }
    if hov { ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
    resp
}
fn with_tip(resp: Response, tip: &str) -> Response { if tip.is_empty() { resp } else { resp.on_hover_text(keys(tip)) } }

pub struct Row { pub l: f32, pub r: f32, pub top: f32, pub h: f32, pub font: f32 }
impl Row {
    pub fn left(&mut self, ui: &mut Ui, id: &str, kind: Btn, ic: Option<Icon>, l: &str, en: bool, on: bool) -> Response { let w = self.width(ui.painter(), ic, l); let r = Rect::from_min_size(pos2(self.l, self.top), vec2(w, self.h)); self.l += w + 4.0; draw_button_sized(ui, r, Id::new(("btn", id)), kind, ic, l, en, on, self.font) }
    pub fn right(&mut self, ui: &mut Ui, id: &str, kind: Btn, ic: Option<Icon>, l: &str, en: bool, on: bool) -> Response { let w = self.width(ui.painter(), ic, l); let r = Rect::from_min_size(pos2(self.r - w, self.top), vec2(w, self.h)); self.r -= w + 4.0; draw_button_sized(ui, r, Id::new(("btn", id)), kind, ic, l, en, on, self.font) }
    pub fn width(&self, p: &Painter, ic: Option<Icon>, label: &str) -> f32 { button_width_sized(p, ic, label, self.h, self.font) }
    pub fn divider_left(&mut self, ui: &Ui) { self.l += 6.0; ui.painter().line_segment([pos2(self.l, self.top + 7.0), pos2(self.l, self.top + self.h - 7.0)], Stroke::new(1.0, th().line_strong)); self.l += 10.0; }
    pub fn divider_right(&mut self, ui: &Ui) { self.r -= 6.0; ui.painter().line_segment([pos2(self.r, self.top + 7.0), pos2(self.r, self.top + self.h - 7.0)], Stroke::new(1.0, th().line_strong)); self.r -= 10.0; }
    pub fn text_right(&mut self, ui: &Ui, text: &str, font: FontId, color: Color32, min_w: f32) {
        let g = ui.painter().layout_no_wrap(text.to_string(), font, color);
        let w = g.size().x.max(min_w);
        put(ui.painter(), pos2(self.r - w + (w - g.size().x) / 2.0, self.top + self.h / 2.0), g, color);
        self.r -= w + 4.0;
    }
    fn act_l(&mut self, ui: &mut Ui, acts: &mut Vec<Action>, id: &str, kind: Btn, ic: Option<Icon>, l: &str, en: bool, on: bool, tip: &str, act: Action) { if with_tip(self.left(ui, id, kind, ic, l, en, on), tip).clicked() { acts.push(act); } }
    fn act_r(&mut self, ui: &mut Ui, acts: &mut Vec<Action>, id: &str, kind: Btn, ic: Option<Icon>, l: &str, en: bool, on: bool, tip: &str, act: Action) { if with_tip(self.right(ui, id, kind, ic, l, en, on), tip).clicked() { acts.push(act); } }
    fn menu_r(&mut self, ui: &mut Ui, id: &str, ic: Icon, l: &str, on: bool, tip: &str) -> Option<Pos2> { let r = with_tip(self.right(ui, id, Btn::Ghost, Some(ic), l, true, on), tip); r.clicked().then(|| pos2(r.rect.left(), r.rect.bottom() + 6.0)) }
}

// --- Stats, Palette, Navigation & Legend ---

pub struct Stats { pub total: usize, pub done: usize, pub active: usize, pub overdue: usize, pub due_soon: usize, pub critical: usize, pub pct: f32, pub cost: f64, pub work: f64, pub start: NaiveDateTime, pub finish: NaiveDateTime, pub over_people: Vec<String> }
#[derive(Default)]
pub struct Palette { pub query: String, pub sel: usize, pub focused: bool }
#[derive(Clone)]
enum PalKind { Act(Action), Task(usize) }
#[derive(Clone)]
struct PalItem { group: &'static str, label: String, detail: String, icon: Icon, kind: PalKind }

fn fuzzy(hay: &str, q: &str) -> Option<i32> {
    if q.is_empty() { return Some(0); }
    let h = hay.to_lowercase();
    if let Some(p) = h.find(q) { return Some(1000 - p as i32 + if p == 0 || h[..p].ends_with(' ') { 200 } else { 0 }); }
    let (mut it, mut gaps) = (h.chars(), 0i32);
    for qc in q.chars() { gaps += it.by_ref().position(|hc| hc == qc)? as i32; }
    Some(300 - gaps.min(250))
}

pub const NAV: [(View, &str, Icon); 7] = [
    (View::Grid, "Grid", Icon::Grid), (View::Board, "Board", Icon::Board), (View::Gantt, "Timeline", Icon::Timeline),
    (View::Tracking, "Tracking", Icon::Tracking), (View::TaskSheet, "Sheet", Icon::Sheet), (View::Calendar, "Calendar", Icon::Calendar), (View::Network, "Network", Icon::Network),
];
pub fn view_in_simple(v: View) -> bool { !matches!(v, View::Tracking | View::TaskSheet | View::Network) }
pub fn view_title(v: View) -> (&'static str, Icon) {
    match v { View::Resources => ("People", Icon::People), View::Workload => ("Workload", Icon::Chart), View::Assistant => ("Assistant", Icon::Chat), _ => NAV.iter().find(|n| n.0 == v).map(|n| (n.1, n.2)).unwrap_or(("Grid", Icon::Grid)) }
}
fn nav_anchor(ui: &Ui, anchors: &mut std::collections::HashMap<&'static str, Rect>, tip: Option<&str>, key: &'static str, r: Rect) {
    let vis = ui.clip_rect().contains_rect(r);
    if tip == Some(key) { if !vis { ui.scroll_to_rect(r, None); } anchors.insert(key, r); } else if vis { anchors.insert(key, r); }
}
fn draw_legend(p: &Painter, row: &mut Row, cy: f32, items: &[(Color32, &str)]) {
    for &(c, l) in items.iter().rev() {
        let g = p.layout_no_wrap(l.to_string(), rg(12.5), th().ink2);
        let (w, x) = (g.size().x + 18.0, row.r - g.size().x - 18.0);
        p.circle_filled(pos2(x + 5.0, cy), 4.0, c); put(p, pos2(x + 14.0, cy), g, th().ink2);
        row.r -= w + 12.0;
    }
}
enum MenuEntry { Sep, Head(&'static str), Act(Option<Icon>, &'static str, &'static str, bool, Action) }

// --- PlanApp chrome ---

impl PlanApp {
    pub fn sidebar_collapsed(&self) -> bool { self.prefs.sidebar_collapsed && !self.compact }
    pub fn sidebar_width(&self) -> f32 { if self.compact { 0.0 } else if self.sidebar_collapsed() { SIDEBAR_MIN } else { SIDEBAR_W } }

    pub fn stats(&self) -> Stats {
        let p = &self.proj;
        let mut s = Stats { total: 0, done: 0, active: 0, overdue: 0, due_soon: 0, critical: 0, pct: 0.0, cost: 0.0, work: 0.0, start: p.start_moment(), finish: p.finish_date(), over_people: p.resources.iter().filter(|r| r.overallocated).map(|r| r.name.clone()).collect() };
        let (mut wsum, mut wdone) = (0.0f64, 0.0f64);
        for t in p.tasks.iter().filter(|t| !t.summary) {
            s.total += 1;
            if t.percent >= 100 { s.done += 1; } else {
                if t.percent > 0 { s.active += 1; }
                let fd = crate::report::finish_day(t.start, t.finish);
                if fd < self.today { s.overdue += 1; } else if (fd - self.today).num_days() <= 7 { s.due_soon += 1; }
                if t.critical { s.critical += 1; }
            }
            let w = (t.duration as f64).max(60.0);
            wsum += w; wdone += w * t.percent as f64 / 100.0;
        }
        s.pct = if wsum > 0.0 { (wdone / wsum) as f32 } else { 0.0 };
        for (t, r) in p.tasks.iter().zip(p.rollup_cost_work()) { if t.level == 1 { s.cost += r.0; s.work += r.1; } }
        s
    }

    pub fn date_range_text(&self) -> String {
        let (s, f) = (self.proj.start_moment().date(), self.proj.finish_date().date());
        if s.year() == f.year() { format!("{} – {}, {}", s.format("%b %-d"), f.format("%b %-d"), f.year()) } else { format!("{} – {}", s.format("%b %-d, %Y"), f.format("%b %-d, %Y")) }
    }

    pub fn sidebar(&mut self, ui: &mut Ui) {
        let (t, rect, p, collapsed) = (th(), ui.max_rect(), ui.painter().clone(), self.sidebar_collapsed());
        p.rect_filled(rect, 0.0, t.sidebar);
        p.line_segment([rect.right_top() + vec2(-0.5, 0.0), rect.right_bottom() + vec2(-0.5, 0.0)], Stroke::new(1.0, t.line));
        let pad = if collapsed { 12.0 } else { 14.0 };
        let (x0, x1, top) = (rect.left() + pad, rect.right() - pad, rect.top() + TITLEBAR_INSET);
        window_drag_area(ui, Rect::from_min_max(rect.min, pos2(rect.right(), top + 58.0)), "sidebar");
        let by = top + 36.0;
        if collapsed {
            let lr = Rect::from_center_size(pos2(rect.center().x, by), vec2(36.0, 36.0));
            logo(&p, lr.center(), 30.0);
            if ui.interact(lr, Id::new("logo"), Sense::click()).on_hover_text(keys("Expand the sidebar  (⌘\\)")).clicked() { self.actions.push(Action::ToggleSidebar); }
        } else {
            logo(&p, pos2(x0 + 15.0, by), 30.0);
            p.text(pos2(x0 + 40.0, by), Align2::LEFT_CENTER, "PlanDeck", display(17.0), t.ink);
            let (ic, tip) = if self.compact { (Icon::Close, "Close") } else { (Icon::Sidebar, "Collapse the sidebar  (⌘\\)") };
            if with_tip(draw_button(ui, Rect::from_center_size(pos2(x1 - 14.0, by), vec2(28.0, 28.0)), Id::new("collapse"), Btn::Ghost, Some(ic), "", true, false), tip).clicked() { self.actions.push(Action::ToggleSidebar); }
        }
        let nr = Rect::from_min_max(pos2(x0, top + 70.0), pos2(x1, top + 106.0));
        if with_tip(draw_button(ui, nr, Id::new("new_task"), Btn::Primary, Some(Icon::Plus), if collapsed { "" } else { "New task" }, true, false), "Add a task above the selected one  (⌘I)").clicked() { self.actions.push(Action::InsertTask); }
        self.anchors.insert("new_task", nr);
        let (y, simple, foot) = (top + 122.0, self.simple(), rect.bottom() - 56.0);
        let nav_rect = Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right() - 1.0, (if collapsed { foot - 35.0 } else { foot }).max(y)));
        let mut nui = ui.new_child(UiBuilder::new().max_rect(nav_rect).id_salt("sidebar_nav"));
        nui.set_clip_rect(nav_rect.intersect(ui.clip_rect()));
        let tip_key = (!self.prefs.tips_done).then(|| crate::easy::TIPS.get(self.tip_step).map(|t| t.0)).flatten();
        let out = ScrollArea::vertical().id_salt("sidebar_nav_scroll").auto_shrink([false, false]).show(&mut nui, |ui| {
            let (p, y0, n_tasks, over_dot) = (ui.painter().clone(), ui.max_rect().top(), self.proj.tasks.iter().filter(|t| !t.summary).count(), self.proj.resources.iter().any(|r| r.overallocated).then_some(t.danger));
            let mut y = y0;
            let sec = |y: &mut f32, title: &str, gap: bool| { if gap { *y += 10.0; } if !collapsed { caps(&p, pos2(x0 + 6.0, *y + 8.0), title, t.ink3); *y += 22.0; } };
            let nav_item = |ui: &mut Ui, y: &mut f32, id: &str, ic: Icon, label: &str, sel: bool, badge: Option<String>, dot: Option<Color32>, tip: &str| -> (Rect, bool) {
                let r = Rect::from_min_max(pos2(x0, *y), pos2(x1, *y + 34.0));
                *y += 36.0;
                let (resp, pp) = (ui.interact(r, Id::new(("nav", id)), Sense::click()), ui.painter());
                if sel { pp.rect_filled(r, 8.0, t.accent_soft); } else if resp.hovered() { pp.rect_filled(r, 8.0, t.hover); }
                let ink = if sel { t.accent_ink } else if resp.hovered() { t.ink } else { t.ink2 };
                icon(pp, ic, if collapsed { r.center() } else { pos2(r.left() + 18.0, r.center().y) }, 16.0, if sel { t.accent } else { ink });
                if !collapsed {
                    pp.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, label, if sel { sb(13.5) } else { md(13.5) }, ink);
                    if let Some(b) = badge {
                        let g = pp.layout_no_wrap(b, md(11.5), if sel { t.accent_ink } else { t.ink3 });
                        let br = Rect::from_min_size(pos2(r.right() - 22.0 - g.size().x, r.center().y - 9.0), vec2(g.size().x + 12.0, 18.0));
                        pp.rect_filled(br, 9.0, if sel { t.surface } else { t.chip });
                        put(pp, pos2(br.left() + 6.0, br.center().y), g, t.ink3);
                    }
                }
                if let Some(dc) = dot { let c = if collapsed { r.center() + vec2(9.0, -8.0) } else { pos2(r.left() + 27.0, r.top() + 9.0) }; pp.circle_filled(c, 4.0, t.sidebar); pp.circle_filled(c, 3.0, dc); }
                (r, if collapsed { with_tip(resp, tip) } else { resp }.clicked())
            };
            sec(&mut y, "VIEWS", false);
            for (k, &(v, label, ic)) in NAV.iter().enumerate() {
                if simple && !view_in_simple(v) { continue; }
                let (r, hit) = nav_item(ui, &mut y, label, ic, label, self.view == v, (v == View::Grid).then(|| n_tasks.to_string()), None, &format!("{label}  (⌘{})", k + 1));
                if let Some(key) = match v { View::Board => Some("nav_board"), View::Gantt => Some("nav_timeline"), _ => None } { nav_anchor(ui, &mut self.anchors, tip_key, key, r); }
                if hit { self.actions.push(Action::SetView(v)); }
            }
            if !ON_WEB && nav_item(ui, &mut y, "assistant", Icon::Chat, "Assistant", self.view == View::Assistant, None, self.assistant.busy().then_some(t.accent), "Assistant  (⌘9)").1 { self.actions.push(Action::SetView(View::Assistant)); }
            sec(&mut y, "TEAM", true);
            for (id, ic, l, v, badge, tip) in [("people", Icon::People, "People", View::Resources, Some(self.proj.resources.len().to_string()), "People  (⌘8)"), ("workload", Icon::Chart, "Workload", View::Workload, None, "Workload  ·  Who is busy when")] {
                if nav_item(ui, &mut y, id, ic, l, self.view == v, badge, over_dot, tip).1 { self.actions.push(Action::SetView(v)); }
            }
            sec(&mut y, "PROJECT", true);
            let (wt_l, wt_t) = if simple { ("Days off", "Working days, hours and holidays (Working time)") } else { ("Working time", "Working time and holidays") };
            for (show, id, ic, l, tip, act) in [(true, "pinfo", Icon::Info, "Project details", "Project details", Action::ProjectInfo), (true, "wtime", Icon::Clock, wt_l, wt_t, Action::WorkingTime), (!simple, "base", Icon::Flag, "Save baseline", "Save the current plan as the baseline", Action::SetBaseline)] {
                if show && nav_item(ui, &mut y, id, ic, l, false, None, None, tip).1 { self.actions.push(act); }
            }
            if !collapsed {
                let r = Rect::from_min_max(pos2(x0, y + 6.0), pos2(x1, y + 40.0));
                y += 42.0;
                let resp = ui.interact(r, Id::new("simple_switch"), Sense::click());
                if resp.hovered() { p.rect_filled(r, 8.0, t.hover); }
                icon(&p, Icon::Sparkle, pos2(r.left() + 18.0, r.center().y), 16.0, if simple { t.accent } else { t.ink2 });
                p.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, "Simple mode", md(13.5), t.ink2);
                toggle_switch(&p, pos2(r.right() - 22.0, r.center().y), simple);
                let tip = if simple { "On: just the basics, in everyday words. Turn off to see every Microsoft Project tool." } else { "Off: every tool is showing. Turn on for just the basics, in everyday words." };
                if resp.on_hover_text(tip).clicked() { self.actions.push(Action::ToggleSimple); }
                nav_anchor(ui, &mut self.anchors, tip_key, "simple_toggle", r);
            }
            ui.advance_cursor_after_rect(Rect::from_min_max(pos2(x0, y0), pos2(x1, y)));
            y - y0
        });
        let (y, off) = (nav_rect.top() + out.inner, out.state.offset.y);
        if off > 0.5 { p.line_segment([nav_rect.left_top(), nav_rect.right_top()], Stroke::new(1.0, t.line)); }
        if off + out.inner_rect.height() < out.content_size.y - 0.5 { fade_edge(&p, Rect::from_min_max(pos2(nav_rect.left(), nav_rect.bottom() - 28.0f32.min(nav_rect.height())), nav_rect.max), t.sidebar, true, false, 14, true); }
        let st = self.stats();
        if !collapsed {
            let card = Rect::from_min_max(pos2(x0, foot - 104.0), pos2(x1, foot - 8.0));
            if card.top() > y + 8.0 {
                p.rect(card, 10.0, t.surface, Stroke::new(1.0, t.line), StrokeKind::Inside);
                let rc = pos2(card.left() + 30.0, card.top() + 32.0);
                ring(&p, rc, 15.0, 4.5, st.pct, t.accent);
                p.text(rc, Align2::CENTER_CENTER, format!("{}", (st.pct * 100.0).round()), sb(11.0), t.ink);
                put(&p, pos2(card.left() + 56.0, card.top() + 24.0), trunc(&p, &self.proj.name, sb(13.0), t.ink, card.width() - 70.0), t.ink);
                p.text(pos2(card.left() + 56.0, card.top() + 42.0), Align2::LEFT_CENTER, format!("{}% complete", (st.pct * 100.0).round()), rg(12.0), t.ink2);
                let days = (st.finish.date() - self.today).num_days();
                let (txt, col) = if st.done == st.total && st.total > 0 { ("All tasks done".into(), t.success) } else if days < 0 { (format!("Finish was {} day{} ago", -days, if days == -1 { "" } else { "s" }), t.danger) } else { (format!("{} day{} to finish", days, if days == 1 { "" } else { "s" }), t.ink2) };
                p.line_segment([pos2(card.left() + 12.0, card.top() + 62.0), pos2(card.right() - 12.0, card.top() + 62.0)], Stroke::new(1.0, t.line));
                icon(&p, Icon::Flag, pos2(card.left() + 20.0, card.top() + 80.0), 13.0, col);
                p.text(pos2(card.left() + 34.0, card.top() + 80.0), Align2::LEFT_CENTER, txt, rg(12.0), col);
            }
        }
        p.line_segment([pos2(rect.left(), foot), pos2(rect.right() - 1.0, foot)], Stroke::new(1.0, t.line));
        let (tic, ttip, next_mode) = match self.prefs.theme { ThemeMode::System => (Icon::Auto, "Theme: match system  (click for light)", ThemeMode::Light), ThemeMode::Light => (Icon::Sun, "Theme: light  (click for dark)", ThemeMode::Dark), ThemeMode::Dark => (Icon::Moon, "Theme: dark  (click to match system)", ThemeMode::System) };
        let btns = [("theme", tic, ttip), ("settings", Icon::Gear, "Settings and display options"), ("help", Icon::Help, "Help and keyboard shortcuts")];
        let count = if collapsed { 2 } else { 3 };
        let (mut bx, mut byy) = (if collapsed { rect.center().x - 17.0 } else { x0 }, if collapsed { foot - (count as f32 - 1.0) * 40.0 + 11.0 } else { foot + 11.0 });
        for &(id, ic, tip) in &btns[..count] {
            let r = Rect::from_min_size(pos2(bx, byy), vec2(34.0, 34.0));
            if draw_button(ui, r, Id::new(("foot", id)), Btn::Ghost, Some(ic), "", true, false).on_hover_text(tip).clicked() {
                match id { "theme" => self.actions.push(Action::SetTheme(next_mode)), "settings" => self.toggle_menu(Menu::Settings, if collapsed { pos2(rect.right() + 6.0, r.bottom()) } else { pos2(r.left(), r.top() - 8.0) }), _ => self.actions.push(Action::About) }
            }
            if collapsed { byy += 40.0; } else { bx += 40.0; }
        }
        if !collapsed {
            let (ks, gs) = if self.compact { ("Search".into(), String::new()) } else { (keys("⌘K"), "Go".into()) };
            let (key, go) = (p.layout_no_wrap(ks, md(12.5), t.ink2), p.layout_no_wrap(gs, rg(12.5), t.ink3));
            let kr = Rect::from_min_max(pos2(x1 - (26.0 + key.size().x + go.size().x), foot + 13.0), pos2(x1, foot + 43.0));
            let resp = ui.interact(kr, Id::new("palette_hint"), Sense::click());
            if resp.hovered() { p.rect_filled(kr, 8.0, t.hover); }
            let kw = put(&p, pos2(kr.left() + 8.0, kr.center().y), key, t.ink2);
            put(&p, pos2(kr.left() + 16.0 + kw, kr.center().y), go, t.ink3);
            if resp.on_hover_text("Command palette – find any action or task").clicked() { self.actions.push(Action::CommandPalette); }
        }
    }

    pub fn drawer(&mut self, ctx: &Context) {
        let (t, screen, before, mut close) = (th(), ctx.content_rect(), self.actions.len(), false);
        let w = SIDEBAR_W.min(screen.width() - 56.0);
        Area::new(Id::new("drawer")).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let (_, scrim) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(if t.dark { 150 } else { 80 }));
            close = scrim.clicked();
            let rect = Rect::from_min_size(screen.min, vec2(w, screen.height()));
            shadow(ui.painter(), rect, 0.0, 24, 0);
            let mut dui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("drawer_sidebar"));
            dui.set_clip_rect(rect);
            self.sidebar(&mut dui);
        });
        let went = self.actions[before..].iter().any(|a| !matches!(a, Action::SetTheme(_) | Action::ToggleSimple | Action::ToggleSidebar));
        if close || went || ctx.input(|i| i.key_pressed(Key::Escape)) { self.drawer_open = false; }
    }

    // --- top bar & search ---

    fn draw_project_title(&mut self, ui: &mut Ui, left: f32, cy: f32, size: f32, max_w: f32) -> Rect {
        let (t, p) = (th(), ui.painter().clone());
        let g = trunc(&p, &self.proj.name, display(size), t.ink, max_w);
        let tr = Rect::from_min_size(pos2(left, cy - g.size().y / 2.0), g.size());
        let resp = ui.interact(tr.expand(4.0), Id::new("title_click"), Sense::click());
        p.galley(tr.min, g, if resp.hovered() { t.accent_ink } else { t.ink });
        if resp.on_hover_text("Edit project details").clicked() { self.actions.push(Action::ProjectInfo); }
        tr
    }

    fn topbar_compact(&mut self, ui: &mut Ui, rect: Rect) {
        let (t, p, cy) = (th(), ui.painter().clone(), rect.top() + 24.0);
        let mr = Rect::from_center_size(pos2(rect.left() + 26.0, cy), vec2(36.0, 36.0));
        if draw_button(ui, mr, Id::new("drawer_btn"), Btn::Ghost, Some(Icon::Menu), "", true, self.drawer_open).on_hover_text("Views, people and settings").clicked() { self.actions.push(Action::ToggleSidebar); }
        let mut row = Row { l: rect.left(), r: rect.right() - 8.0, top: cy - 18.0, h: 36.0, font: BTN_FONT };
        if row.right(ui, "more", Btn::Ghost, Some(Icon::Layers), "", true, matches!(self.menu, Some((Menu::Launcher, _)))).on_hover_text("File, export and project menu").clicked() { self.toggle_menu(Menu::Launcher, pos2(rect.right() - 238.0, rect.top() + 46.0)); }
        row.act_r(ui, &mut self.actions, "save", if self.dirty { Btn::Primary } else { Btn::Ghost }, Some(Icon::Save), "", true, false, "Save", Action::Save);
        row.act_r(ui, &mut self.actions, "redo", Btn::Ghost, Some(Icon::Redo), "", !self.redo.is_empty(), false, "Redo", Action::Redo);
        row.act_r(ui, &mut self.actions, "undo", Btn::Ghost, Some(Icon::Undo), "", !self.undo.is_empty(), false, "Undo", Action::Undo);
        let (left, limit) = (mr.right() + 8.0, row.r - 6.0);
        let tr = self.draw_project_title(ui, left, cy - 9.0, 17.0, (limit - left - if self.dirty { 14.0 } else { 0.0 }).max(20.0));
        if self.dirty { p.circle_filled(pos2(tr.right() + 9.0, tr.center().y), 3.5, t.warn); }
        let (leaves, dates) = (self.proj.tasks.iter().filter(|t| !t.summary).count(), self.date_range_text());
        let meta = format!("{dates}  ·  {leaves} task{}", if leaves == 1 { "" } else { "s" });
        let fits = p.layout_no_wrap(meta.clone(), rg(12.0), t.ink2).size().x <= limit - left;
        put(&p, pos2(left, cy + 11.0), trunc(&p, if fits { &meta } else { &dates }, rg(12.0), t.ink2, limit - left), t.ink2);
    }

    pub fn topbar(&mut self, ui: &mut Ui, rect: Rect) {
        if self.compact { return self.topbar_compact(ui, rect); }
        let (t, p, left, ty) = (th(), ui.painter().clone(), rect.left() + PAD + 6.0, rect.top() + 26.0);
        window_drag_area(ui, rect, "topbar");
        let tr = self.draw_project_title(ui, left, ty, 21.0, (rect.width() * 0.42).max(160.0));
        let (txt, dot, fill, ink) = if self.dirty { ("Unsaved", t.warn, t.warn_soft, if t.dark { t.warn } else { mix(t.warn, Color32::BLACK, 0.35) }) }
            else if self.path.is_some() { ("Saved", t.success, t.success_soft, if t.dark { t.success } else { mix(t.success, Color32::BLACK, 0.25) }) }
            else { ("Not saved yet", t.ink3, t.chip, t.ink2) };
        let g = p.layout_no_wrap(txt.into(), md(11.5), ink);
        let pr = Rect::from_min_size(pos2(tr.right() + 12.0, ty - 11.0), vec2(g.size().x + 26.0, 22.0));
        p.rect_filled(pr, 11.0, fill);
        p.circle_filled(pos2(pr.left() + 10.0, ty), 3.0, dot);
        put(&p, pos2(pr.left() + 18.0, ty), g, ink);
        let pill_tip = if self.path.is_none() { "This plan isn't saved to a file yet. PlanDeck keeps a copy, so closing the window won't lose it. Click Save to keep it as a file." } else if self.dirty { "Some changes aren't saved to the file yet" } else { "Everything is saved" };
        ui.interact(pr, Id::new("saved_pill"), Sense::hover()).on_hover_text(pill_tip);
        let mut bx = pr.right();
        if let Some(ext) = self.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_uppercase()) { bx = pill(&p, pos2(pr.right() + 6.0, ty), &ext, md(10.5), t.chip, t.ink2).right(); }
        let title_end = if cfg!(target_arch = "wasm32") { bx } else {
            let (on, g) = (self.prefs.autosave && self.path.is_some(), p.layout_no_wrap("AutoSave".into(), md(11.5), t.ink2));
            let sr = Rect::from_min_size(pos2(bx + 12.0, ty - 12.0), vec2(g.size().x + 52.0, 24.0));
            let resp = ui.interact(sr, Id::new("autosave_switch"), Sense::click());
            if resp.hovered() { p.rect_filled(sr, 12.0, t.hover); }
            put(&p, pos2(sr.left() + 8.0, ty), g, t.ink2);
            toggle_switch(&p, pos2(sr.right() - 22.0, ty), on);
            let tip = if on { format!("Saving automatically {}. Change how often in Settings.", self.prefs.autosave_when()) } else if self.path.is_none() { "Save automatically. You'll pick where to save the project first.".into() } else { format!("Save automatically {}", self.prefs.autosave_when()) };
            if resp.on_hover_text(tip).clicked() { self.actions.push(Action::ToggleAutoSave); }
            sr.right()
        };
        let (my, mut x, leaves, np) = (rect.top() + 52.0, left, self.proj.tasks.iter().filter(|t| !t.summary).count(), self.proj.resources.len());
        icon(&p, Icon::Calendar, pos2(x + 6.0, my), 13.0, t.ink3);
        x += 18.0;
        let mut parts = vec![self.date_range_text()];
        if leaves > 0 && self.proj.tasks.iter().any(|t| !t.summary && t.percent < 100) {
            let f = self.proj.finish_date().date();
            parts.push(format!("{} {}", if f < self.today { "should have finished" } else { "finishes" }, crate::easy::relative_days(f, self.today)));
        }
        parts.extend([format!("{leaves} task{}", if leaves == 1 { "" } else { "s" }), format!("{np} {}", if np == 1 { "person" } else { "people" })]);
        if !self.proj.manager.trim().is_empty() { parts.push(format!("Managed by {}", self.proj.manager.trim())); }
        for (k, s) in parts.into_iter().enumerate() {
            if k > 0 { p.circle_filled(pos2(x + 8.0, my), 1.5, t.ink3); x += 16.0; }
            x += put(&p, pos2(x, my), p.layout_no_wrap(s, rg(12.5), t.ink2), t.ink2);
        }
        let mut row = Row { l: rect.left(), r: rect.right() - PAD - 4.0, top: rect.top() + 20.0, h: 34.0, font: BTN_FONT };
        if row.right(ui, "more", Btn::Ghost, Some(Icon::Layers), "", true, matches!(self.menu, Some((Menu::Launcher, _)))).on_hover_text("File, export and project menu").clicked() { self.toggle_menu(Menu::Launcher, pos2(row.r - 230.0, rect.top() + 58.0)); }
        row.act_r(ui, &mut self.actions, "save", if self.dirty { Btn::Primary } else { Btn::Outline }, Some(Icon::Save), "Save", true, false, "Save  (⌘S)", Action::Save);
        row.act_r(ui, &mut self.actions, "open", Btn::Ghost, Some(Icon::Folder), "", true, false, "Open a project  (⌘O)", Action::Open);
        row.divider_right(ui);
        row.act_r(ui, &mut self.actions, "redo", Btn::Ghost, Some(Icon::Redo), "", !self.redo.is_empty(), false, "Redo  (⇧⌘Z)", Action::Redo);
        row.act_r(ui, &mut self.actions, "undo", Btn::Ghost, Some(Icon::Undo), "", !self.undo.is_empty(), false, "Undo  (⌘Z)", Action::Undo);
        row.divider_right(ui);
        let sw = (row.r - x.max(title_end) - 40.0).clamp(0.0, 320.0);
        if sw > 140.0 { self.search_box(ui, Rect::from_min_max(pos2(row.r - sw, rect.top() + 20.0), pos2(row.r, rect.top() + 54.0))); }
    }

    fn search_box(&mut self, ui: &mut Ui, sr: Rect) {
        let (t, id, p) = (th(), Id::new("search_box"), ui.painter().clone());
        let (focused, hovered) = (ui.memory(|m| m.has_focus(id)), ui.rect_contains_pointer(sr));
        p.rect(sr, 9.0, if focused { t.surface } else if hovered { t.hover } else { t.sunken }, Stroke::new(if focused { 1.5 } else { 1.0 }, if focused { t.accent } else { t.line }), StrokeKind::Inside);
        if focused { p.rect_stroke(sr.expand(3.0), 11.0, Stroke::new(3.0, mix(t.accent, t.bg, 0.8)), StrokeKind::Inside); }
        icon(&p, Icon::Search, pos2(sr.left() + 18.0, sr.center().y), 14.0, if focused { t.accent } else { t.ink3 });
        let er = Rect::from_min_max(pos2(sr.left() + 32.0, sr.top() + 2.0), pos2(sr.right() - if self.filtering() { 96.0 } else { 40.0 }, sr.bottom() - 2.0));
        let r = ui.put(er, TextEdit::singleline(&mut self.filter).id(id).frame(Frame::NONE).font(rg(13.5)).hint_text(RichText::new("Search tasks, people, notes or fields").color(t.ink3)).margin(vec2(2.0, 0.0)).vertical_align(Align::Center).desired_width(er.width()));
        if self.focus_search { r.request_focus(); self.focus_search = false; }
        if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) { self.filter.clear(); r.surrender_focus(); }
        if r.changed() { (self.grid_scroll_y, self.scroll_y, self.board_scroll) = (0.0, 0.0, 0.0); }
        if self.filtering() {
            let n = (0..self.proj.tasks.len()).filter(|&i| self.task_matches(i)).count();
            let cr = Rect::from_center_size(pos2(sr.right() - 16.0, sr.center().y), vec2(22.0, 22.0));
            let resp = ui.interact(cr, Id::new("search_clear"), Sense::click());
            p.circle_filled(cr.center(), 9.0, if resp.hovered() { t.line_strong } else { t.chip });
            icon(&p, Icon::Close, cr.center(), 9.0, t.ink2);
            if resp.on_hover_text("Clear the search").clicked() { self.filter.clear(); }
            p.text(pos2(cr.left() - 6.0, sr.center().y), Align2::RIGHT_CENTER, format!("{n} found"), md(11.5), if n == 0 { t.danger } else { t.accent_ink });
        } else if !focused {
            let g = p.layout_no_wrap(keys("⌘F"), md(10.5), t.ink3);
            let w = (g.size().x + 12.0).max(28.0);
            keycap(&p, Rect::from_min_max(pos2(sr.right() - 8.0 - w, sr.center().y - 10.0), pos2(sr.right() - 8.0, sr.center().y + 10.0)), g, t.surface, t.ink3, 5.0);
        }
    }

    // --- toolbar ---

    fn done_toggle_label(&self) -> String { if self.prefs.hide_done { format!("{} hidden", self.hidden_done_count()) } else { "Completed".into() } }

    fn done_toggle(&mut self, ui: &mut Ui, row: &mut Row, icon_only: bool) {
        let (h, l) = (self.prefs.hide_done, if icon_only { String::new() } else { self.done_toggle_label() });
        row.act_r(ui, &mut self.actions, "done_toggle", if h { Btn::Outline } else { Btn::Ghost }, Some(Icon::Check), &l, true, !h, if h { "Completed tasks are hidden – click to show them" } else { "Completed tasks are showing – click to hide them" }, Action::ToggleDoneTasks);
    }

    fn board_people_label(&self) -> String {
        match self.board_people() {
            BoardPeople::Everyone => "Everyone".into(),
            BoardPeople::Nobody => "No one assigned".into(),
            BoardPeople::Person(u) => { let n = self.proj.resources.iter().find(|r| r.uid == u).map(|r| r.name.trim()).unwrap_or(""); if n.chars().count() > 18 { format!("{}…", n.chars().take(17).collect::<String>()) } else { n.into() } }
        }
    }

    pub fn toolbar(&mut self, ui: &mut Ui, rect: Rect) {
        if self.drag.is_some() && !matches!(self.view, View::Gantt | View::Tracking) { self.drag = None; }
        if !self.compact { self.toolbar_row(ui, rect); return; }
        let need = self.toolbar_need.max(rect.width());
        let mut bar = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("toolbar_bar"));
        bar.set_clip_rect(rect.intersect(ui.clip_rect()));
        let out = ScrollArea::horizontal().id_salt("toolbar_scroll").auto_shrink([false, false]).scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut bar, |ui| { let (r, _) = ui.allocate_exact_size(vec2(need, rect.height()), Sense::hover()); self.toolbar_row(ui, r) });
        self.toolbar_need = need - out.inner;
        let (off, p, bg) = (out.state.offset.x, ui.painter(), th().bg);
        if off > 1.0 { fade_edge(p, Rect::from_min_max(rect.min, pos2(rect.left() + 28.0, rect.bottom())), bg, false, true, 12, false); }
        if off + rect.width() < need - 1.0 { fade_edge(p, Rect::from_min_max(pos2(rect.right() - 28.0, rect.top()), rect.max), bg, false, false, 12, false); }
        if self.toolbar_need > rect.width() + 0.5 && (self.toolbar_need - need).abs() > 0.5 { ui.ctx().request_repaint(); }
    }

    fn toolbar_row(&mut self, ui: &mut Ui, rect: Rect) -> f32 {
        let (t, p, phone) = (th(), ui.painter().clone(), self.compact);
        let (mut compact, very_compact, (title, ic)) = (phone || rect.width() < 1380.0, !phone && rect.width() < 900.0, view_title(self.view));
        let mut row = Row { l: rect.left() + PAD + 6.0, r: rect.right() - PAD - 4.0, top: rect.top() + 6.0, h: 40.0, font: TOOLBAR_FONT };
        icon(&p, ic, pos2(row.l + 9.0, rect.center().y), 17.0, t.accent);
        row.l += 34.0 + put(&p, pos2(row.l + 26.0, rect.center().y), p.layout_no_wrap(title.into(), sb(15.0), t.ink), t.ink);
        row.divider_left(ui);
        let (has_sel, simple, task_view) = (!self.sel.is_empty(), self.simple(), matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet | View::Board));
        let all_done = has_sel && self.sel.iter().all(|&i| self.proj.tasks.get(i).is_some_and(|t| t.percent >= 100));
        let done_label = match (all_done, simple) { (true, _) => "Reopen", (false, true) => "Done!", (false, false) => "Complete" };
        let bw = |ic: Option<Icon>, l: &str| row.width(&p, ic, l) + 4.0;
        let sum_w = |items: &[(Option<Icon>, &str)]| items.iter().map(|&(ic, l)| bw(ic, l)).sum::<f32>();
        let left_full = if task_view {
            sum_w(&[(Some(Icon::Plus), "Task"), (Some(Icon::Milestone), "Milestone"), (Some(Icon::Check), done_label), (Some(Icon::Info), "Details"), (Some(Icon::Trash), "")]) + 22.0 + if self.view != View::Board && !simple { bw(Some(Icon::Layers), "Summary") + 22.0 + 4.0 * bw(Some(Icon::Link), "") } else { 0.0 }
        } else { 0.0 };
        if matches!(self.view, View::Grid | View::TaskSheet | View::Board) {
            let mut rf = if self.view != View::TaskSheet { bw(Some(Icon::Sparkle), "Insights") } else { 0.0 };
            if self.view == View::Board { rf += bw(Some(Icon::People), &self.board_people_label()); } else { rf += sum_w(&[(Some(Icon::ChevronDown), "Expand"), (Some(Icon::ChevronRight), "Collapse"), (Some(Icon::Check), &self.done_toggle_label())]); }
            if self.view == View::Grid { rf += sum_w(&[(Some(Icon::Bookmark), "Views"), (Some(Icon::GroupBy), "Group"), (Some(Icon::Sort), "Sort"), (Some(Icon::Filter), "Filter")]) + 22.0; } else if self.view == View::TaskSheet { rf += bw(Some(Icon::Filter), "Filter") + 22.0; }
            compact = phone || row.r - row.l - 8.0 - rf < left_full;
        } else if matches!(self.view, View::Gantt | View::Tracking) {
            let mut rf = sum_w(&[(Some(Icon::Fit), "All"), (None, "Months"), (None, "Weeks"), (None, "Days"), (None, "Today"), (Some(Icon::Filter), "Filter")]) + 44.0;
            if !simple { rf += sum_w(&[(Some(Icon::Sparkle), "Overview"), (Some(Icon::Flag), "Baseline"), (Some(Icon::Target), "Critical")]); }
            if self.prefs.hide_done { rf += bw(Some(Icon::Check), &self.done_toggle_label()) + 22.0; }
            compact = compact || row.r - row.l - 8.0 - rf < left_full;
        }
        let lbl = |s: &'static str| if compact { "" } else { s };
        if self.prefs.hide_done && matches!(self.view, View::Gantt | View::Tracking | View::Calendar) { self.done_toggle(ui, &mut row, very_compact); row.divider_right(ui); }
        match self.view {
            View::Gantt | View::Tracking => {
                if let Some(pos) = row.menu_r(ui, "timeline_filter", Icon::Filter, lbl("Filter"), self.grid_filter_active(), "Show only tasks that match a status, due date, person or flag") { self.toggle_menu(Menu::Filter, pos); }
                row.divider_right(ui);
                for (id, l, z, tip) in [("z_all", "All", None, "Fit the whole project in the window"), ("z_months", "Months", Some(1), "See months at a glance  (⌘−)"), ("z_weeks", "Weeks", Some(3), "See week by week"), ("z_days", "Days", Some(6), "See every day  (⌘+)")] {
                    let act = match z { Some(1) => self.zoom <= 1, Some(3) => (2..=4).contains(&self.zoom), Some(_) => self.zoom >= 5, None => false };
                    row.act_r(ui, &mut self.actions, id, Btn::Ghost, z.is_none().then_some(Icon::Fit), l, true, act, tip, z.map(Action::SetZoom).unwrap_or(Action::ZoomEntire));
                }
                row.act_r(ui, &mut self.actions, "today", Btn::Outline, None, "Today", true, false, "Scroll to today", Action::GoToToday);
                row.divider_right(ui);
                if !simple {
                    let trk = self.view == View::Tracking;
                    for (show, id, ic, l, en, on, tip, act) in [(!very_compact, "strip", Icon::Sparkle, "Overview", true, self.show_timeline, "Show the project overview strip above the chart", Action::ToggleTimelineStrip), (true, "baseline", Icon::Flag, "Baseline", !trk, self.show_baseline || trk, "Show baseline bars under the tasks", Action::ToggleBaseline), (true, "crit", Icon::Target, "Critical", !trk, self.show_critical || trk, "Highlight the tasks that decide the finish date", Action::ToggleCritical)] {
                        if show { row.act_r(ui, &mut self.actions, id, Btn::Ghost, Some(ic), lbl(l), en, on, tip, act); }
                    }
                }
            }
            View::Calendar => {
                let m = chrono::NaiveDate::from_ymd_opt(self.cal_month.year(), self.cal_month.month(), 1).unwrap();
                if row.right(ui, "cal_next", Btn::Ghost, Some(Icon::ChevronRight), "", true, false).on_hover_text("Next month").clicked() { self.cal_month = m + chrono::Duration::days(32); }
                row.text_right(ui, &m.format("%B %Y").to_string(), sb(14.0), t.ink, 130.0);
                if row.right(ui, "cal_prev", Btn::Ghost, Some(Icon::ChevronLeft), "", true, false).on_hover_text("Previous month").clicked() { self.cal_month = m - chrono::Duration::days(1); }
                if row.right(ui, "cal_today", Btn::Outline, None, "Today", true, false).clicked() { self.cal_month = self.today; }
                if row.right(ui, "cal_start", Btn::Ghost, Some(Icon::Flag), lbl("Start"), true, false).on_hover_text("Go to the month the project starts").clicked() { self.cal_month = self.proj.start_moment().date(); }
                if !simple { row.act_r(ui, &mut self.actions, "cal_crit", Btn::Ghost, Some(Icon::Target), lbl("Critical"), true, self.show_critical, "", Action::ToggleCritical); }
            }
            View::Network => {
                if row.right(ui, "net_reset", Btn::Outline, Some(Icon::Fit), "Reset", true, false).clicked() { self.net_offset = vec2(24.0, 24.0); }
                if !compact { row.divider_right(ui); draw_legend(&p, &mut row, rect.center().y, &[(t.danger, "Critical"), (t.accent, "Scheduled"), (t.success, "Done")]); }
            }
            View::Resources => {
                row.act_r(ui, &mut self.actions, "res_del", Btn::Ghost, Some(Icon::Trash), lbl("Remove"), self.res_sel.is_some(), false, "Remove the selected person", Action::DeleteResource);
                row.act_r(ui, &mut self.actions, "res_add", Btn::Soft, Some(Icon::Plus), "Person", true, false, "Add a person or resource", Action::AddResource);
            }
            View::Workload => {
                if row.right(ui, "workload_today", Btn::Ghost, Some(Icon::Today), if very_compact { "" } else { "Today" }, true, false).on_hover_text("Scroll to this week").clicked() { self.work_scroll_x = self.work_today_scroll; }
                if !very_compact { row.divider_right(ui); draw_legend(&p, &mut row, rect.center().y, &[(t.success, "Planned"), (t.warn, "Full"), (t.danger, "Overbooked")]); }
            }
            View::Grid | View::TaskSheet => {
                self.done_toggle(ui, &mut row, compact && !self.prefs.hide_done || very_compact);
                if !very_compact {
                    let grp = self.view == View::Grid && self.prefs.grid_group != GridGroup::None;
                    row.act_r(ui, &mut self.actions, "collapse_all", Btn::Ghost, Some(Icon::ChevronRight), lbl("Collapse"), true, false, if grp { "Fold every group" } else { "Collapse all summary tasks" }, Action::CollapseAll);
                    row.act_r(ui, &mut self.actions, "expand_all", Btn::Ghost, Some(Icon::ChevronDown), lbl("Expand"), true, false, if grp { "Open every group" } else { "Expand all summary tasks" }, Action::ExpandAll);
                }
                row.divider_right(ui);
                let menus: &[(&str, Icon, &str, bool, &str, Menu)] = if self.view == View::Grid {
                    &[("grid_views", Icon::Bookmark, "Views", matches!(self.menu, Some((Menu::Views, _))), "Saved views: filters, sort and grouping", Menu::Views), ("grid_group", Icon::GroupBy, "Group", self.prefs.grid_group != GridGroup::None, "Group the task list by phase, person or status", Menu::Group), ("grid_sort", Icon::Sort, "Sort", !self.grid_sort_specs().is_empty(), "Sort by a column, or add another column to the sort", Menu::Sort), ("grid_filter", Icon::Filter, "Filter", self.grid_filter_active(), "Show only tasks that match a status, due date, person or flag", Menu::Filter)]
                } else { &[("sheet_filter", Icon::Filter, "Filter", self.grid_filter_active(), "Show only tasks that match a status, due date, person or flag", Menu::Filter)] };
                for &(id, ic, name, on, tip, m) in menus { if let Some(pos) = row.menu_r(ui, id, ic, lbl(name), on, tip) { self.toggle_menu(m, pos); } }
            }
            View::Board => {
                let (on, open, icon_only) = (self.board_people() != BoardPeople::Everyone, matches!(self.menu, Some((Menu::BoardPeople, _))), very_compact || compact && self.board_people() == BoardPeople::Everyone);
                let (l, tip) = (if icon_only { String::new() } else { self.board_people_label() }, if on { format!("Showing cards for {} – click to choose someone else", self.board_people_label()) } else { "Show only one person's cards".into() });
                let resp = row.right(ui, "board_people", if on { Btn::Outline } else { Btn::Ghost }, Some(Icon::People), &l, true, on || open).on_hover_text(tip);
                if resp.clicked() { self.toggle_menu(Menu::BoardPeople, pos2(resp.rect.left(), rect.bottom() + 4.0)); }
            }
            View::Assistant => if row.right(ui, "ai_new", Btn::Ghost, Some(Icon::Plus), lbl("New chat"), !self.assistant.msgs.is_empty() || self.assistant.busy(), false).on_hover_text("Start a new conversation").clicked() { self.assistant_new_chat(); },
        }
        if matches!(self.view, View::Grid | View::Board) && !very_compact { row.act_r(ui, &mut self.actions, "cards", Btn::Ghost, Some(Icon::Sparkle), lbl("Insights"), true, !self.prefs.hide_summary, "Show or hide the project summary cards", Action::ToggleSummaryCards); }
        let avail = row.r - row.l - 8.0;
        let (compact, very_compact) = (phone || avail < left_full, !phone && avail < 480.0);
        let lbl = |s: &'static str| if compact { "" } else { s };
        if task_view {
            row.act_l(ui, &mut self.actions, "add", Btn::Soft, Some(Icon::Plus), if very_compact { "" } else { "Task" }, true, false, "Insert a task  (⌘I)", Action::InsertTask);
            row.act_l(ui, &mut self.actions, "ms", Btn::Ghost, Some(Icon::Milestone), lbl("Milestone"), true, false, "Insert a milestone", Action::InsertMilestone);
            if self.view != View::Board && !simple {
                row.act_l(ui, &mut self.actions, "sum", Btn::Ghost, Some(Icon::Layers), lbl("Summary"), true, false, "Put the selected tasks under a new summary task", Action::InsertSummary);
                row.divider_left(ui);
                for (id, ic, en, tip, act) in [("outdent", Icon::Outdent, has_sel, "Outdent  (⇧Tab)", Action::Outdent), ("indent", Icon::Indent, has_sel, "Indent – make a subtask  (Tab)", Action::Indent), ("link", Icon::Link, self.sel.len() > 1, "Link the selected tasks, finish to start  (⌘L)", Action::Link), ("unlink", Icon::Unlink, has_sel, "Remove links of the selected tasks", Action::Unlink)] {
                    row.act_l(ui, &mut self.actions, id, Btn::Ghost, Some(ic), "", en, false, tip, act);
                }
            }
            row.divider_left(ui);
            for (id, ic, l, en, on, tip, act) in [("done", Icon::Check, lbl(done_label), has_sel, all_done, "Mark the selected tasks complete", Action::Percent(if all_done { 0 } else { 100 })), ("details", Icon::Info, lbl("Details"), self.primary().is_some(), false, "Task details  (⇧F2 or double-click)", Action::TaskInfo), ("dup", Icon::Copy, "", has_sel, false, "Duplicate the selected tasks  (⌘D)", Action::Duplicate), ("del", Icon::Trash, "", has_sel, false, "Delete the selected tasks  (Delete)", Action::Delete)] {
                row.act_l(ui, &mut self.actions, id, Btn::Ghost, Some(ic), l, en, on, tip, act);
            }
        }
        row.r - row.l
    }

    // --- summary cards ---

    fn issue_count(&self, ctx: &Context) -> usize {
        use std::hash::{Hash, Hasher};
        let (p, mut h) = (&self.proj, std::collections::hash_map::DefaultHasher::new());
        (self.today, p.cycle_warning, p.tasks.len(), p.resources.len()).hash(&mut h);
        for t in &p.tasks { (t.summary, t.start, t.finish, t.deadline, t.percent, t.duration, t.assignments.len()).hash(&mut h); for a in &t.assignments { (a.res, a.units.to_bits()).hash(&mut h); } }
        for r in &p.resources { (r.uid, r.overallocated, r.kind, r.max_units.to_bits()).hash(&mut h); }
        let (key, id) = (h.finish(), Id::new("issue_count_cache"));
        if let Some((k, n)) = ctx.data(|d| d.get_temp::<(u64, usize)>(id)) { if k == key { return n; } }
        let n = self.issues().len();
        ctx.data_mut(|d| d.insert_temp(id, (key, n)));
        n
    }

    pub fn summary_cards(&mut self, ui: &mut Ui, rect: Rect) {
        let (t, p, s, simple, issue_count) = (th(), ui.painter().clone(), self.stats(), self.simple(), self.issue_count(ui.ctx()));
        let n = if simple { 3 } else { 5 };
        let w = (rect.width() - 12.0 * (n as f32 - 1.0)) / n as f32;
        let card = |k: usize| Rect::from_min_size(pos2(rect.left() + k as f32 * (w + 12.0), rect.top()), vec2(w, rect.height()));
        let draw_card = |r: Rect, ic: Icon, title: &str, ic_col: Color32, big_txt: &str, big_col: Color32, sub_txt: Option<(&str, Color32)>| {
            p.rect(r, CARD_R, t.surface, Stroke::new(1.0, t.line), StrokeKind::Inside);
            icon(&p, ic, pos2(r.left() + 24.0, r.top() + 24.0), 14.0, ic_col);
            p.text(pos2(r.left() + 38.0, r.top() + 24.0), Align2::LEFT_CENTER, title, md(12.5), t.ink2);
            let g = p.layout_no_wrap(big_txt.to_string(), display(25.0), big_col);
            let gw = g.size().x;
            p.galley(pos2(r.left() + 16.0, r.top() + 42.0), g, big_col);
            if let Some((st, sc)) = sub_txt { let x = r.left() + 22.0 + gw; put(&p, pos2(x, r.top() + 55.0), trunc(&p, st, rg(12.0), sc, r.right() - x - 12.0), sc); }
        };
        let r = card(0);
        draw_card(r, Icon::Target, "Progress", t.accent, &format!("{}%", (s.pct * 100.0).round()), t.ink, Some((&format!("{} of {} done", s.done, s.total), t.ink2)));
        progress_bar(&p, Rect::from_min_size(pos2(r.left() + 16.0, r.bottom() - 18.0), vec2(w - 32.0, 6.0)), s.pct, t.chip, t.accent, 6.0, false);

        let (r, days) = (card(1), (s.finish.date() - self.today).num_days());
        let (txt, col) = if s.total > 0 && s.done == s.total { ("finished".into(), t.success) } else if days < 0 { (format!("{} days late", -days), t.danger) } else { (format!("in {} day{}", days, if days == 1 { "" } else { "s" }), t.ink2) };
        draw_card(r, Icon::Calendar, "Finish date", t.phases[4], &s.finish.format("%b %-d").to_string(), t.ink, Some((&txt, col)));
        let el = ((self.today.and_hms_opt(12, 0, 0).unwrap() - s.start).num_minutes() as f32 / (s.finish - s.start).num_minutes().max(1) as f32).clamp(0.0, 1.0);
        let bar = Rect::from_min_size(pos2(r.left() + 16.0, r.bottom() - 18.0), vec2(w - 32.0, 6.0));
        progress_bar(&p, bar, el, t.chip, t.phases[4], 6.0, true);
        let dot = pos2(bar.left() + bar.width() * el, bar.center().y);
        p.circle_filled(dot, 5.0, t.surface);
        p.circle_stroke(dot, 4.0, Stroke::new(2.0, t.phases[4]));

        let (r, att) = (card(2), issue_count > 0);
        let aresp = ui.interact(r, Id::new("attention_card"), Sense::click());
        draw_card(r, Icon::Alert, "Needs attention", if att { t.danger } else { t.success }, &issue_count.to_string(), if att { t.danger } else { t.ink }, Some((if att { "to look at – click to see" } else { "all good" }, t.ink2)));
        if aresp.hovered() { p.rect_stroke(r, CARD_R, Stroke::new(1.5, t.accent), StrokeKind::Inside); ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
        pill(&p, pos2(r.left() + 14.0, r.bottom() - 18.0), &format!("{} due this week", s.due_soon), md(11.0), t.warn_soft, if t.dark { t.warn } else { mix(t.warn, Color32::BLACK, 0.4) });
        if aresp.on_hover_text("See what needs attention and fix it in one click").clicked() { self.toggle_menu(Menu::Attention, pos2(r.left(), r.bottom() + 6.0)); }
        if simple { return; }

        let r = card(3);
        draw_card(r, Icon::Network, "Critical path", t.phases[3], &s.critical.to_string(), t.ink, Some((if s.critical == 1 { "open task" } else { "open tasks" }, t.ink2)));
        let (txt, fill, ink) = if s.over_people.is_empty() { ("Nobody is overbooked".into(), t.success_soft, if t.dark { t.success } else { mix(t.success, Color32::BLACK, 0.3) }) } else { (format!("{} overbooked", s.over_people.join(", ")), t.danger_soft, t.danger) };
        let g = trunc(&p, &txt, md(11.0), ink, w - 50.0);
        let pr = Rect::from_min_size(pos2(r.left() + 14.0, r.bottom() - 29.0), vec2(g.size().x + 16.0, 22.0));
        p.rect_filled(pr, 11.0, fill);
        put(&p, pos2(pr.left() + 8.0, pr.center().y), g, ink);

        let r = card(4);
        draw_card(r, Icon::Coins, "Budget", t.phases[6], money(s.cost, &self.proj.currency).trim_end_matches(".00"), t.ink, None);
        let ay = r.bottom() - 18.0;
        let ax = avatar_stack(&p, r.left() + 26.0, ay, &self.proj.resources, 5);
        put(&p, pos2(ax + 2.0, ay), trunc(&p, &format!("{} hours of work", fmt_num(s.work.round())), rg(12.0), t.ink2, r.right() - ax - 16.0), t.ink2);
    }

    // --- menus ---

    pub fn toggle_menu(&mut self, m: Menu, at: Pos2) { self.menu = if matches!(self.menu, Some((cur, _)) if cur == m) { None } else { Some((m, at)) }; }
    fn apply_grid_view_change(&mut self, group_changed: bool) {
        if group_changed { self.grid_groups_closed.clear(); }
        let shown = self.grid_task_rows();
        self.sel.retain(|i| shown.contains(i)); self.grid_scroll_y = 0.0; self.save_prefs();
    }
    fn menu_act(&mut self, ui: &mut Ui, close: &mut bool, ic: Option<Icon>, l: &str, k: &str, en: bool, act: Action) {
        if menu_row(ui, ic.into(), l, RowTrail::Key(&keys(k)), en, false).0 { self.actions.push(act); *close = true; }
    }
    fn menu_entries(&mut self, ui: &mut Ui, close: &mut bool, entries: &[MenuEntry]) {
        for e in entries { match e { MenuEntry::Sep => separator(ui), MenuEntry::Head(h) => heading(ui, h), MenuEntry::Act(ic, l, k, en, a) => self.menu_act(ui, close, *ic, l, k, *en, a.clone()) } }
    }
    fn col_toggles_menu(&mut self, ui: &mut Ui) {
        for c in self.grid_movable_order() { let on = !self.grid_col_hidden(c); if menu_switch(ui, &self.gcol_title(c), on) { self.actions.push(Action::ShowColumn(c, !on)); } }
    }
    fn assigned_counts(&self, rows: &[usize]) -> (usize, Vec<(u32, String, usize)>) {
        let nobody = rows.iter().filter(|&&i| self.proj.tasks[i].assignments.is_empty()).count();
        let people = self.proj.resources.iter().map(|r| (r.uid, r.name.clone(), rows.iter().filter(|&&i| self.proj.tasks[i].assignments.iter().any(|a| a.res == r.uid)).count())).collect();
        (nobody, people)
    }

    pub fn show_menu(&mut self, ctx: &Context) {
        let Some((m, at)) = self.menu.take() else { return };
        let (t, screen, mut close) = (th(), ctx.content_rect(), false);
        let from_below = at.y > screen.center().y;
        let max_h = if from_below { at.y - screen.top() - 16.0 } else { screen.bottom() - at.y - 16.0 };
        let menu_salt = match m { Menu::Views => format!("views:{}", self.prefs.saved_views.len()), _ => format!("{m:?}") };
        let (has_sel, simple) = (!self.sel.is_empty(), self.simple());
        let task_sel = has_sel && matches!(self.view, View::Grid | View::Board | View::Gantt | View::Tracking | View::TaskSheet);
        let can_paste = task_sel && self.task_clip.as_ref().is_some_and(|c| !c.is_empty());

        let area = Area::new(Id::new("chrome_menu")).order(Order::Foreground).fixed_pos(at).pivot(if from_below { Align2::LEFT_BOTTOM } else { Align2::LEFT_TOP }).constrain(true).show(ctx, |ui| {
            floating_frame(12.0, 6, 10, 30, (150, 34)).show(ui, |ui| {
                ui.set_width(258.0);
                ScrollArea::vertical().id_salt(menu_salt).max_height(max_h.max(200.0) - 12.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.set_width(258.0); ui.spacing_mut().item_spacing.y = 0.0;
                    use MenuEntry::{Act as A, Head as H, Sep as S};
                    match m {
                        Menu::Launcher => {
                            self.menu_entries(ui, &mut close, &[H("File"), A(Some(Icon::File), "New project", "⌘N", true, Action::New), A(Some(Icon::Folder), "Open…", "⌘O", true, Action::Open)]);
                            let recent: Vec<_> = self.recent_files().into_iter().filter(|p| Some(p) != self.path.as_ref()).take(5).collect();
                            for path in recent {
                                let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                                self.menu_act(ui, &mut close, None, &name, "", true, Action::OpenPath(path));
                            }
                            let (can_u, can_r) = (!self.undo.is_empty(), !self.redo.is_empty());
                            self.menu_entries(ui, &mut close, &[
                                A(Some(Icon::Save), "Save", "⌘S", true, Action::Save), A(None, "Save as…", "⇧⌘S", true, Action::SaveAs), A(Some(Icon::Download), "Export to Project XML…", "", true, Action::ExportXml), A(None, "Export to spreadsheet (CSV)…", "", true, Action::ExportCsv), A(Some(Icon::Calendar), "Export to calendar (.ics)…", "", true, Action::ExportIcs), A(Some(Icon::Link), "Share link…", "", true, Action::ShareLink), A(Some(Icon::Sparkle), "Open the sample project", "", true, Action::LoadSample),
                                S, H("Edit"), A(Some(Icon::Undo), "Undo", "⌘Z", can_u, Action::Undo), A(Some(Icon::Redo), "Redo", "⇧⌘Z", can_r, Action::Redo), S, A(Some(Icon::Cut), "Cut", "⌘X", task_sel, Action::Cut), A(Some(Icon::Copy), "Copy", "⌘C", task_sel, Action::Copy), A(Some(Icon::Paste), "Paste", "⌘V", can_paste, Action::Paste), A(Some(Icon::Copy), "Duplicate", "⌘D", task_sel, Action::Duplicate),
                                S, H("Project"), A(Some(Icon::Info), "Project details…", "", true, Action::ProjectInfo), A(Some(Icon::Clock), "Working time and holidays…", "", true, Action::WorkingTime), A(Some(Icon::Flag), "Save baseline", "", true, Action::SetBaseline), A(None, "Clear baseline", "", true, Action::ClearBaseline), A(Some(Icon::People), "Add a person", "", true, Action::AddResource),
                                S, H("Insights"), A(Some(Icon::Target), "Odds of finishing on time…", "", true, Action::ShowForecast), A(Some(Icon::Flag), "Get back on track…", "", true, Action::Rescue), A(Some(Icon::Note), "Status report…", "", true, Action::StatusReport),
                            ]);
                            if !ON_WEB { self.menu_act(ui, &mut close, Some(Icon::Clock), "Time machine…", "", true, Action::ShowHistory); }
                            self.menu_entries(ui, &mut close, &[A(Some(Icon::Layers), "Compare with another file…", "", true, Action::CompareFile), A(None, "Merge changes from another copy…", "", true, Action::MergeFile), S, A(Some(Icon::Command), "Command palette", "⌘K", true, Action::CommandPalette), A(Some(Icon::Help), "Help and shortcuts", "F1", true, Action::About)]);
                            if ON_WEB { self.menu_act(ui, &mut close, Some(Icon::Download), "Get the desktop app…", "", true, Action::GetDesktop); }
                        }
                        Menu::Settings => {
                            heading(ui, "Appearance");
                            for (mode, ic) in [(ThemeMode::System, Icon::Auto), (ThemeMode::Light, Icon::Sun), (ThemeMode::Dark, Icon::Moon)] { if menu_pick(ui, Some(ic), mode.label(), self.prefs.theme == mode) { self.actions.push(Action::SetTheme(mode)); } }
                            heading(ui, "Text size");
                            for (z, l) in [(1.0f32, "Normal"), (1.15, "Large"), (1.3, "Extra large")] { if menu_pick(ui, None, l, (self.prefs.ui_scale - z).abs() < 0.01) { self.actions.push(Action::SetScale(z)); } }
                            separator(ui); if menu_switch(ui, "Simple mode", simple) { self.actions.push(Action::ToggleSimple); }
                            if !cfg!(target_arch = "wasm32") {
                                separator(ui); heading(ui, "Auto save");
                                let autosave = if self.prefs.autosave { self.prefs.autosave_every() } else { 0 };
                                if menu_switch(ui, "Save automatically", autosave != 0) { self.actions.push(Action::ToggleAutoSave); }
                                for (secs, l) in [(1, "After every change"), (300, "Every 5 minutes"), (600, "Every 10 minutes"), (1800, "Every 30 minutes")] { if menu_pick(ui, Some(Icon::Clock), l, autosave == secs) { self.actions.push(Action::SetAutoSave(secs)); } }
                            }
                            separator(ui); heading(ui, "Show");
                            if menu_switch(ui, "Summary cards", !self.prefs.hide_summary) { self.actions.push(Action::ToggleSummaryCards); }
                            if menu_switch(ui, "Completed tasks", !self.prefs.hide_done) { self.actions.push(Action::ToggleDoneTasks); }
                            if !simple { for (l, v) in [("Critical path", &mut self.show_critical), ("Baseline bars", &mut self.show_baseline), ("Outline numbers", &mut self.show_wbs), ("Overview strip on the timeline", &mut self.show_timeline)] { if menu_switch(ui, l, *v) { *v = !*v; } } }
                            self.menu_entries(ui, &mut close, &[S, A(Some(Icon::ChevronDown), "Expand all", "", true, Action::ExpandAll), A(Some(Icon::ChevronRight), "Collapse all", "", true, Action::CollapseAll), S, H("Grid columns")]);
                            self.col_toggles_menu(ui);
                            self.menu_entries(ui, &mut close, &[A(None, "Auto-fit all columns", "", true, Action::AutoFitColumns), A(None, "Reset column order", "", true, Action::ResetColumns)]);
                            if !cfg!(target_arch = "wasm32") {
                                separator(ui); heading(ui, &format!("Updates  ·  version {}", crate::update::CURRENT));
                                self.menu_act(ui, &mut close, Some(Icon::Download), "Check for updates", "", true, Action::CheckForUpdates);
                                if crate::update::managed_by().is_none() && menu_switch(ui, "Install updates automatically", !self.prefs.manual_updates) { self.actions.push(Action::ToggleAutoUpdate); }
                            }
                        }
                        Menu::Filter => {
                            ui.set_width(280.0);
                            let before = self.grid_filter.clone();
                            heading(ui, "Quick filters");
                            if menu_pick(ui, Some(Icon::Alert), "Overdue", self.grid_filter.due == Some(DueRange::Overdue)) { self.grid_filter.due = Some(DueRange::Overdue); }
                            if menu_pick(ui, Some(Icon::Calendar), "Due this week", self.grid_filter.due == Some(DueRange::Week)) { self.grid_filter.due = Some(DueRange::Week); }
                            if menu_pick(ui, Some(Icon::People), "No one assigned", self.grid_filter.person == Some(PersonPick::Nobody)) { self.grid_filter.person = Some(PersonPick::Nobody); }
                            if menu_pick(ui, Some(Icon::Target), "Not started", self.grid_filter.status == Some(TaskProgress::NotStarted)) { self.grid_filter.status = Some(TaskProgress::NotStarted); }
                            if menu_pick(ui, Some(Icon::Clock), "In progress", self.grid_filter.status == Some(TaskProgress::InProgress)) { self.grid_filter.status = Some(TaskProgress::InProgress); }
                            separator(ui); heading(ui, "Status");
                            for (v, l) in [(None, "Any status"), (Some(TaskProgress::NotStarted), "Not started"), (Some(TaskProgress::InProgress), "In progress"), (Some(TaskProgress::Done), "Done")] { if menu_pick(ui, None, l, self.grid_filter.status == v) { self.grid_filter.status = v; } }
                            separator(ui); heading(ui, "Due");
                            for (v, l) in [(None, "Any due date"), (Some(DueRange::Overdue), "Overdue"), (Some(DueRange::Today), "Due today"), (Some(DueRange::Week), "Due this week"), (Some(DueRange::Month), "Due in 30 days")] { if menu_pick(ui, None, l, self.grid_filter.due == v) { self.grid_filter.due = v; } }
                            separator(ui); heading(ui, "Assigned to");
                            let base: Vec<usize> = (0..self.proj.tasks.len()).filter(|&i| !self.proj.tasks[i].summary && self.task_matches(i) && !self.done_hidden(i)).collect();
                            let (nobody, people) = self.assigned_counts(&base);
                            if menu_person(ui, None, "Anyone", base.len(), self.grid_filter.person.is_none()) { self.grid_filter.person = None; }
                            if menu_person(ui, None, "No one assigned", nobody, self.grid_filter.person == Some(PersonPick::Nobody)) { self.grid_filter.person = Some(PersonPick::Nobody); }
                            for (_, name, n) in people { let pick = PersonPick::Person(name.clone()); if menu_person(ui, Some(&name), &name, n, self.grid_filter.person.as_ref() == Some(&pick)) { self.grid_filter.person = Some(pick); } }
                            separator(ui); heading(ui, "Show only");
                            for (l, v) in [("Critical path", &mut self.grid_filter.critical), ("Milestones", &mut self.grid_filter.milestone), ("Tasks with notes", &mut self.grid_filter.notes)] { if menu_switch(ui, l, *v) { *v = !*v; } }
                            separator(ui); if menu_switch(ui, "Completed tasks", !self.prefs.hide_done) { self.actions.push(Action::ToggleDoneTasks); }
                            self.menu_entries(ui, &mut close, &[S, A(Some(Icon::Close), "Clear filters", "", true, Action::ClearGridFilters), A(Some(Icon::Bookmark), "Save this view…", "", true, Action::SaveGridView)]);
                            if self.grid_filter != before { self.apply_grid_view_change(false); }
                        }
                        Menu::Sort => {
                            heading(ui, "Sorted by");
                            let sort_rows: Vec<_> = self.grid_sort_specs().iter().map(|&(c, d)| (format!("{} {}", self.gcol_title(c), if d { "↓" } else { "↑" }), c)).collect();
                            if sort_rows.is_empty() { menu_note(ui, 30.0, &[(15.0, "Outline order", 12.5)]); }
                            for (k, (title, col)) in sort_rows.iter().enumerate() { self.menu_act(ui, &mut close, Some(Icon::Close), &format!("{}. {title}", k + 1), "Remove", true, Action::RemoveGridSort(*col)); }
                            let sort_any = !self.prefs.grid_sort.is_empty();
                            if sort_any { separator(ui); self.menu_act(ui, &mut close, Some(Icon::Close), "Clear the sort", "", true, Action::ClearGridSort); }
                            separator(ui); heading(ui, "Quick sort");
                            use crate::grid::GCol;
                            for (l, col, d) in [("Name (A–Z)", GCol::Name, false), ("Start (earliest)", GCol::Start, false), ("Finish (earliest)", GCol::Finish, false), ("Duration (shortest)", GCol::Duration, false), ("Person (A–Z)", GCol::Assigned, false), ("Done (least first)", GCol::Pct, false), ("Finish (latest)", GCol::Finish, true), ("Duration (longest)", GCol::Duration, true)] { self.menu_act(ui, &mut close, Some(Icon::Sort), l, "", true, Action::SortGrid(col, d, false)); }
                            separator(ui); if sort_any { menu_note(ui, 48.0, &[(13.0, "Add more columns from a column's menu.", 12.0), (32.0, "Sorting flattens the outline.", 12.0)]); }
                        }
                        Menu::Group => {
                            heading(ui, "Group tasks by");
                            for (g, l, k) in [(GridGroup::None, "None", "Outline"), (GridGroup::Phase, "Phase", "Summaries"), (GridGroup::Person, "Person", "First assigned"), (GridGroup::Status, "Status", "Progress")] {
                                let trail = if self.prefs.grid_group == g { RowTrail::Check } else { RowTrail::Key(k) };
                                if menu_row(ui, RowLead::Icon(if g == GridGroup::None { Icon::Grid } else { Icon::GroupBy }), l, trail, true, false).0 && self.prefs.grid_group != g { self.prefs.grid_group = g; self.apply_grid_view_change(true); }
                            }
                            separator(ui); menu_note(ui, 54.0, &[(14.0, "Work tasks only; summaries are left out.", 12.0), (33.0, "Multi-person tasks use their first person.", 12.0)]);
                        }
                        Menu::Views => {
                            heading(ui, "Saved views");
                            self.menu_act(ui, &mut close, Some(Icon::Plus), "Save this view…", "", true, Action::SaveGridView);
                            if self.prefs.saved_views.is_empty() { menu_note(ui, 52.0, &[(14.0, "No saved views yet.", 12.5), (33.0, "Set filters, sort or grouping, then save.", 12.0)]); } else {
                                separator(ui);
                                let names: Vec<String> = self.prefs.saved_views.iter().map(|v| v.name.clone()).collect();
                                for (k, name) in names.iter().enumerate() {
                                    let (hit, del) = menu_row(ui, RowLead::Icon(Icon::Bookmark), name, RowTrail::Trash(k), true, false);
                                    if del { self.actions.push(Action::DeleteGridView(k)); close = true; } else if hit { self.actions.push(Action::ApplyGridView(k)); close = true; }
                                }
                            }
                        }
                        Menu::Columns => {
                            self.menu_entries(ui, &mut close, &[H("Sort by name"), A(Some(Icon::Sort), "Name (A–Z)", "", true, Action::SortGrid(crate::grid::GCol::Name, false, false)), A(None, "Name (Z–A)", "", true, Action::SortGrid(crate::grid::GCol::Name, true, false)), S, A(None, "Auto-fit all columns", "", true, Action::AutoFitColumns), S, H("Show columns")]);
                            self.col_toggles_menu(ui);
                            self.menu_entries(ui, &mut close, &[S, A(None, "Reset column order", "", true, Action::ResetColumns)]);
                        }
                        Menu::Column(c) => {
                            if let Some((_, desc)) = self.grid_sort_pos(c) {
                                self.menu_entries(ui, &mut close, &[A(Some(Icon::Sort), if desc { "Sorted, reverse" } else { "Sorted" }, "", false, Action::ClearGridSort), A(None, "Turn the sort around", "", true, Action::ReverseGridSort(c)), A(Some(Icon::Close), "Remove this sort", "", true, Action::RemoveGridSort(c))]);
                            } else {
                                self.menu_entries(ui, &mut close, &[A(Some(Icon::Sort), "Sort ascending", "", true, Action::SortGrid(c, false, false)), A(None, "Sort descending", "", true, Action::SortGrid(c, true, false))]);
                                if !self.grid_sort_specs().is_empty() { self.menu_entries(ui, &mut close, &[A(None, "Add to the sort", "", true, Action::SortGrid(c, false, true)), A(None, "Add to the sort, largest first", "", true, Action::SortGrid(c, true, true))]); }
                            }
                            let vis: Vec<_> = self.grid_movable_order().into_iter().filter(|&x| !self.grid_col_hidden(x)).collect();
                            let (pos, last) = (vis.iter().position(|&x| x == c).unwrap_or(0), vis.len().saturating_sub(1));
                            self.menu_entries(ui, &mut close, &[S, A(Some(Icon::ChevronLeft), "Move left", "", pos > 0, Action::MoveColumn(c, pos.saturating_sub(1))), A(Some(Icon::ChevronRight), "Move right", "", pos < last, Action::MoveColumn(c, pos + 1)), A(None, "Move to the start", "", pos > 0, Action::MoveColumn(c, 0)), A(None, "Move to the end", "", pos < last, Action::MoveColumn(c, last)), S, A(None, "Auto-fit width", "", true, Action::AutoFitColumn(c)), A(Some(Icon::Close), "Hide this column", "", true, Action::ShowColumn(c, false)), A(None, "Reset column order", "", true, Action::ResetColumns), S, H("Show columns")]);
                            self.col_toggles_menu(ui);
                            separator(ui); menu_note(ui, 28.0, &[(14.0, "Tip: drag a header to move it, drag its edge to resize it", 12.0)]);
                        }
                        Menu::Row(_) => {
                            self.menu_entries(ui, &mut close, &[
                                A(Some(Icon::Info), "Open details", "⇧F2", true, Action::TaskInfo), A(Some(Icon::Timeline), "Show on the timeline", "", true, Action::ScrollToTask), A(Some(Icon::Note), "Notes…", "", true, Action::Notes), A(Some(Icon::People), "Assign people…", "", true, Action::AssignResources), S,
                                A(Some(Icon::Copy), "Duplicate", "⌘D", true, Action::Duplicate), A(Some(Icon::Copy), "Copy", "⌘C", true, Action::Copy), A(Some(Icon::Cut), "Cut", "⌘X", true, Action::Cut), A(Some(Icon::Paste), "Paste", "⌘V", can_paste, Action::Paste), S,
                                A(Some(Icon::Check), "Mark complete", "", has_sel, Action::Percent(100)), A(None, "Mark in progress (50%)", "", has_sel, Action::Percent(50)), A(None, "Mark not started", "", has_sel, Action::Percent(0)), S,
                                A(Some(Icon::Plus), "Insert task above", "⌘I", true, Action::InsertTask), A(Some(Icon::Milestone), "Insert milestone above", "", true, Action::InsertMilestone), A(Some(Icon::Layers), "Group under a summary task", "", true, Action::InsertSummary), A(Some(Icon::Indent), "Make subtask (indent)", "Tab", true, Action::Indent),
                                A(Some(Icon::Outdent), "Promote (outdent)", "⇧Tab", true, Action::Outdent), A(None, "Move up", "⌥⇧↑", true, Action::MoveUp), A(None, "Move down", "⌥⇧↓", true, Action::MoveDown), A(Some(Icon::Link), "Link selected tasks", "⌘L", true, Action::Link), A(Some(Icon::Unlink), "Remove links", "", true, Action::Unlink),
                            ]);
                            if !simple { self.menu_entries(ui, &mut close, &[A(None, "Schedule manually", "", true, Action::SetMode(TaskMode::Manual)), A(None, "Schedule automatically", "", true, Action::SetMode(TaskMode::Auto))]); }
                            separator(ui);
                            if menu_row(ui, RowLead::Icon(Icon::Trash), "Delete task", RowTrail::Key("⌫"), true, true).0 { self.actions.push(Action::Delete); close = true; }
                        }
                        Menu::BoardPeople => {
                            heading(ui, "Show cards for");
                            let (filtering, pick) = (self.filtering(), self.board_people());
                            let cards: Vec<usize> = (0..self.proj.tasks.len()).filter(|&i| !self.proj.tasks[i].summary && (!filtering || self.task_matches(i))).collect();
                            let (nobody, people) = self.assigned_counts(&cards);
                            let mut list = vec![(BoardPeople::Everyone, "Everyone".into(), cards.len())];
                            list.extend(people.into_iter().map(|(uid, name, n)| (BoardPeople::Person(uid), name, n)));
                            list.push((BoardPeople::Nobody, "No one assigned".into(), nobody));
                            for (k, (choice, name, n)) in list.iter().enumerate() {
                                if k == 1 || *choice == BoardPeople::Nobody { separator(ui); }
                                if menu_person(ui, matches!(choice, BoardPeople::Person(_)).then_some(name.as_str()), name, *n, *choice == pick) { self.board_people = *choice; self.board_scroll = 0.0; close = true; }
                            }
                        }
                        Menu::Attention => {
                            ui.set_width(340.0); heading(ui, "Needs attention");
                            let issues: Vec<_> = self.issues().into_iter().take(10).map(|is| {
                                use crate::easy::Issue;
                                let short = |i: usize| crate::easy::short_name(&self.proj.tasks[i].name);
                                let fixes = match &is {
                                    Issue::Overdue(i) => vec![("Show".into(), Action::RevealTask(*i)), ("Mark done".into(), Action::MarkDone(*i))],
                                    Issue::Deadline(i) => vec![("Show".into(), Action::RevealTask(*i)), ("Open details".into(), Action::RevealTaskInfo(*i))],
                                    Issue::Overbooked { a, b, .. } => vec![(format!("Do \"{}\" after \"{}\"", short(*b), short(*a)), Action::LinkPair(self.proj.tasks[*a].uid, self.proj.tasks[*b].uid)), ("Show".into(), Action::RevealTask(*b))],
                                    Issue::Loop => vec![("Show the links".into(), Action::SetView(View::Gantt))],
                                };
                                (self.issue_text(&is), fixes)
                            }).collect();
                            if issues.is_empty() {
                                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                                icon(ui.painter(), Icon::Check, pos2(r.left() + 20.0, r.center().y), 15.0, t.success);
                                ui.painter().text(pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, "Nothing needs attention. Nice!", md(13.0), t.ink);
                            }
                            for (k, (text, fixes)) in issues.iter().enumerate() {
                                if k > 0 { separator(ui); }
                                Frame::NONE.inner_margin(Margin { left: 12, right: 10, top: 8, bottom: 8 }).show(ui, |ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                    ui.label(RichText::new(text).font(rg(13.0)).color(t.ink));
                                    ui.horizontal_wrapped(|ui| {
                                        for (k2, (l, act)) in fixes.iter().enumerate() {
                                            let (fill, ink) = if k2 == 0 { (t.accent_soft, t.accent_ink) } else { (t.chip, t.ink2) };
                                            if ui.add(Button::new(RichText::new(l).font(md(12.5)).color(ink)).fill(fill).stroke(Stroke::NONE).corner_radius(7.0)).clicked() { self.actions.push(act.clone()); close = true; }
                                        }
                                    });
                                });
                            }
                        }
                    }
                });
            });
        });
        let (rect, (pressed, pos, esc)) = (area.response.rect, ctx.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos(), i.key_pressed(Key::Escape))));
        if esc || (pressed && pos.is_some_and(|p| !rect.contains(p))) { close = true; }
        if !close { self.menu = Some((m, at)); }
    }

    // --- command palette ---

    fn palette_items(&self, q: &str) -> Vec<PalItem> {
        let (mut out, q) = (Vec::<(i32, PalItem)>::new(), q.trim().to_lowercase());
        let mut add = |group: &'static str, label: &str, detail: &str, icon: Icon, kind: PalKind, boost: i32| {
            let detail = keys(detail);
            if let Some(s) = fuzzy(label, &q).or_else(|| fuzzy(&detail, &q).map(|s| s / 3)) { out.push((s + boost, PalItem { group, label: label.into(), detail, icon, kind })); }
        };
        for (k, &(v, l, ic)) in NAV.iter().enumerate() { if !self.simple() || view_in_simple(v) { add("Go to", &format!("{l} view"), &format!("⌘{}", k + 1), ic, PalKind::Act(Action::SetView(v)), 20); } }
        add("Go to", "People view", "⌘8", Icon::People, PalKind::Act(Action::SetView(View::Resources)), 20);
        add("Go to", "Workload view", "", Icon::Chart, PalKind::Act(Action::SetView(View::Workload)), 20);
        if !ON_WEB { add("Go to", "Assistant", "⌘9", Icon::Chat, PalKind::Act(Action::SetView(View::Assistant)), 20); }
        let mut acts: Vec<(&str, &str, Icon, Action)> = vec![
            ("Odds of finishing on time (forecast)", "", Icon::Target, Action::ShowForecast), ("Get back on track (ways to meet a date)", "", Icon::Flag, Action::Rescue), ("Status report (copy or PDF)", "", Icon::Note, Action::StatusReport), ("Time machine: earlier versions", "", Icon::Clock, Action::ShowHistory),
            ("Compare with another file", "", Icon::Layers, Action::CompareFile), ("Merge changes from another copy", "", Icon::Layers, Action::MergeFile), ("New task", "⌘I", Icon::Plus, Action::InsertTask), ("New milestone", "", Icon::Milestone, Action::InsertMilestone),
            ("Group under a summary task", "", Icon::Layers, Action::InsertSummary), ("Duplicate selected tasks", "⌘D", Icon::Copy, Action::Duplicate), ("Copy selected tasks", "⌘C", Icon::Copy, Action::Copy), ("Cut selected tasks", "⌘X", Icon::Cut, Action::Cut),
            ("Paste tasks", "⌘V", Icon::Paste, Action::Paste), ("Mark complete", "", Icon::Check, Action::Percent(100)), ("Mark not started", "", Icon::Check, Action::Percent(0)), ("Indent task", "Tab", Icon::Indent, Action::Indent),
            ("Outdent task", "⇧Tab", Icon::Outdent, Action::Outdent), ("Link selected tasks", "⌘L", Icon::Link, Action::Link), ("Remove links", "", Icon::Unlink, Action::Unlink), ("Delete selected tasks", "⌫", Icon::Trash, Action::Delete),
            ("Task details", "⇧F2", Icon::Info, Action::TaskInfo), ("Search tasks", "⌘F", Icon::Search, Action::FocusSearch), ("Filter tasks…", "", Icon::Filter, Action::OpenMenu(Menu::Filter)), ("Sort tasks…", "", Icon::Sort, Action::OpenMenu(Menu::Sort)),
            ("Group tasks…", "", Icon::GroupBy, Action::OpenMenu(Menu::Group)), ("Saved views…", "", Icon::Bookmark, Action::OpenMenu(Menu::Views)), ("Toggle critical path", "", Icon::Target, Action::ToggleCritical), ("Toggle baseline bars", "", Icon::Flag, Action::ToggleBaseline),
            ("Toggle summary cards", "", Icon::Sparkle, Action::ToggleSummaryCards), ("Show or hide completed tasks", "", Icon::Check, Action::ToggleDoneTasks), ("Toggle sidebar", "⌘\\", Icon::Sidebar, Action::ToggleSidebar), ("Toggle auto save", "", Icon::Save, Action::ToggleAutoSave),
            ("Scroll to today", "", Icon::Today, Action::GoToToday), ("Zoom in", "⌘+", Icon::ZoomIn, Action::ZoomIn), ("Zoom out", "⌘−", Icon::ZoomOut, Action::ZoomOut), ("Show the whole project", "", Icon::Fit, Action::ZoomEntire),
            ("Expand all", "", Icon::ChevronDown, Action::ExpandAll), ("Collapse all", "", Icon::ChevronRight, Action::CollapseAll), ("Light theme", "", Icon::Sun, Action::SetTheme(ThemeMode::Light)), ("Dark theme", "", Icon::Moon, Action::SetTheme(ThemeMode::Dark)),
            ("Match system theme", "", Icon::Auto, Action::SetTheme(ThemeMode::System)), ("Save", "⌘S", Icon::Save, Action::Save), ("Save as…", "⇧⌘S", Icon::Save, Action::SaveAs), ("Open project…", "⌘O", Icon::Folder, Action::Open),
            ("New project", "⌘N", Icon::File, Action::New), ("Export to Project XML…", "", Icon::Download, Action::ExportXml), ("Export to CSV…", "", Icon::Download, Action::ExportCsv), ("Export to calendar (.ics)…", "", Icon::Calendar, Action::ExportIcs),
            ("Share a link to this plan…", "", Icon::Link, Action::ShareLink), ("Undo", "⌘Z", Icon::Undo, Action::Undo), ("Redo", "⇧⌘Z", Icon::Redo, Action::Redo), ("Project details", "", Icon::Info, Action::ProjectInfo),
            ("Working time and holidays", "", Icon::Clock, Action::WorkingTime), ("Save baseline", "", Icon::Flag, Action::SetBaseline), ("Clear baseline", "", Icon::Flag, Action::ClearBaseline), ("Add a person", "", Icon::People, Action::AddResource),
            ("Open the sample project", "", Icon::Sparkle, Action::LoadSample), ("Help and keyboard shortcuts", "F1", Icon::Help, Action::About), (if self.simple() { "Turn off Simple mode (show all tools)" } else { "Turn on Simple mode" }, "", Icon::Sparkle, Action::ToggleSimple), ("What needs attention?", "", Icon::Alert, Action::ShowAttention),
            ("Show the tips again", "", Icon::Help, Action::ShowTips), ("Check for updates", "", Icon::Download, Action::CheckForUpdates), ("Select all tasks", "⌘A", Icon::Check, Action::SelectAll), ("Scroll to the selected task", "⌃⇧F5", Icon::Timeline, Action::ScrollToTask),
        ];
        if ON_WEB { acts.retain(|a| !matches!(a.3, Action::ShowHistory)); acts.push(("Get the desktop app", "", Icon::Download, Action::GetDesktop)); }
        for (l, k, ic, a) in acts { add("Actions", l, k, ic, PalKind::Act(a), 0); }
        for (k, v) in self.prefs.saved_views.iter().enumerate() { add("Views", &format!("View: {}", v.name), "", Icon::Bookmark, PalKind::Act(Action::ApplyGridView(k)), 10); }
        for (l, ic, a) in [("Save this Grid view…", Icon::Bookmark, Action::SaveGridView), ("Clear Grid filters, sort and grouping", Icon::Close, Action::ResetGridView), ("Auto-fit all Grid columns", Icon::Fit, Action::AutoFitColumns)] { add("Views", l, "", ic, PalKind::Act(a), 0); }
        if !q.is_empty() {
            for path in self.recent_files().into_iter().filter(|p| Some(p) != self.path.as_ref()) {
                let (name, dir) = (path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default());
                add("Recent files", &format!("Open {name}"), &dir, Icon::Folder, PalKind::Act(Action::OpenPath(path)), 0);
            }
            let wbs = self.proj.wbs_numbers();
            for (i, t) in self.proj.tasks.iter().enumerate() {
                if let Some(s) = fuzzy(&t.name, &q) {
                    let detail = format!("#{}  ·  {}  ·  {}", wbs.get(i).cloned().unwrap_or_default(), t.finish.format("%b %-d"), if t.percent >= 100 { "done".into() } else { format!("{}%", t.percent) });
                    let ic = if t.summary { Icon::Layers } else if t.is_milestone() { Icon::Milestone } else if t.percent >= 100 { Icon::Check } else { Icon::Timeline };
                    out.push((s + 40, PalItem { group: "Tasks", label: t.name.clone(), detail, icon: ic, kind: PalKind::Task(i) }));
                }
            }
        }
        out.sort_by(|a, b| b.0.cmp(&a.0));
        let mut items: Vec<PalItem> = out.into_iter().map(|x| x.1).take(40).collect();
        let mut order: Vec<&'static str> = if q.is_empty() { vec!["Go to", "Actions"] } else { vec![] };
        if !q.is_empty() { for it in &items { if !order.contains(&it.group) { order.push(it.group); } } }
        items.sort_by_key(|i| order.iter().position(|g| *g == i.group).unwrap_or(9));
        items
    }

    pub fn show_palette(&mut self, ctx: &Context) {
        let Some(mut pal) = self.palette.take() else { return };
        let (t, items) = (th(), self.palette_items(&pal.query));
        let (up, down, enter) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter)));
        if !items.is_empty() { if up { pal.sel = pal.sel.checked_sub(1).unwrap_or(items.len() - 1); } if down { pal.sel = (pal.sel + 1) % items.len(); } }
        pal.sel = pal.sel.min(items.len().saturating_sub(1));
        let (mut chosen, screen) = (None::<PalItem>, ctx.content_rect());
        let w = 620.0f32.min(screen.width() - 40.0);
        let modal = Modal::new(Id::new("palette")).area(Modal::default_area(Id::new("palette")).anchor(Align2::CENTER_TOP, vec2(0.0, (screen.height() * 0.12).max(40.0))))
            .backdrop_color(Color32::from_black_alpha(if t.dark { 140 } else { 70 })).frame(floating_frame(16.0, 0, 24, 60, (160, 50))).show(ctx, |ui| {
                ui.set_width(w); ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let (ir, _) = ui.allocate_exact_size(vec2(w, 58.0), Sense::hover());
                icon(ui.painter(), Icon::Search, pos2(ir.left() + 26.0, ir.center().y), 17.0, t.accent);
                let er = Rect::from_min_max(pos2(ir.left() + 46.0, ir.top() + 10.0), pos2(ir.right() - 70.0, ir.bottom() - 10.0));
                let r = ui.put(er, TextEdit::singleline(&mut pal.query).id(Id::new("palette_input")).frame(Frame::NONE).font(rg(17.0)).hint_text(RichText::new("Type a command, view or task name…").color(t.ink3)).margin(vec2(0.0, 0.0)).vertical_align(Align::Center).desired_width(er.width()));
                if !pal.focused { r.request_focus(); pal.focused = true; }
                if r.changed() { pal.sel = 0; }
                let g = ui.painter().layout_no_wrap("esc".into(), md(11.0), t.ink3);
                keycap(ui.painter(), Rect::from_center_size(pos2(ir.right() - 34.0, ir.center().y), vec2(36.0, 22.0)), g, t.sunken, t.ink3, 6.0);
                ui.painter().line_segment([pos2(ir.left(), ir.bottom()), pos2(ir.right(), ir.bottom())], Stroke::new(1.0, t.line));
                ScrollArea::vertical().max_height((screen.height() * 0.55).min(440.0)).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add_space(6.0);
                    if items.is_empty() { let (r, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover()); ui.painter().text(r.center(), Align2::CENTER_CENTER, "Nothing matches – try another word", rg(14.0), t.ink3); }
                    let mut last_group = "";
                    for (k, it) in items.iter().enumerate() {
                        if it.group != last_group { last_group = it.group; let (hr, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover()); caps(ui.painter(), pos2(hr.left() + 20.0, hr.center().y + 3.0), &it.group.to_uppercase(), t.ink3); }
                        let (rr, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                        let (rr, sel) = (rr.shrink2(vec2(8.0, 1.0)), k == pal.sel);
                        if resp.hovered() && ui.input(|i| i.pointer.delta().length_sq() > 0.0) { pal.sel = k; }
                        if sel { ui.painter().rect_filled(rr, 9.0, t.accent_soft); if up || down { ui.scroll_to_rect(rr, None); } }
                        let ic_bg = Rect::from_center_size(pos2(rr.left() + 22.0, rr.center().y), vec2(28.0, 28.0));
                        ui.painter().rect_filled(ic_bg, 7.0, if sel { t.surface } else { t.chip });
                        icon(ui.painter(), it.icon, ic_bg.center(), 14.0, if sel { t.accent } else { t.ink2 });
                        let dg = ui.painter().layout_no_wrap(it.detail.clone(), md(11.5), t.ink3);
                        let dw = dg.size().x;
                        put(ui.painter(), pos2(rr.left() + 46.0, rr.center().y), trunc(ui.painter(), &it.label, if sel { md(14.0) } else { rg(14.0) }, if sel { t.accent_ink } else { t.ink }, rr.width() - 90.0 - dw), t.ink);
                        if !it.detail.is_empty() {
                            let kr = Rect::from_min_size(pos2(rr.right() - dw - 22.0, rr.center().y - 11.0), vec2(dw + 14.0, 22.0));
                            if it.group != "Tasks" { keycap(ui.painter(), kr, dg, if sel { t.surface } else { t.sunken }, t.ink3, 6.0); } else { put(ui.painter(), pos2(kr.left() + 7.0, kr.center().y), dg, t.ink3); }
                        }
                        if resp.clicked() { chosen = Some(it.clone()); }
                    }
                    ui.add_space(6.0);
                });
                let (fr, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
                let (p, mut x) = (ui.painter(), fr.left() + 18.0);
                p.rect_filled(fr, CornerRadius { nw: 0, ne: 0, sw: 16, se: 16 }, t.sunken);
                p.line_segment([fr.left_top(), fr.right_top()], Stroke::new(1.0, t.line));
                for (k, l) in [("↑↓", "to move"), ("↵", "to run"), ("esc", "to close")] {
                    let g = p.layout_no_wrap(k.into(), md(11.0), t.ink2);
                    let kr = Rect::from_min_size(pos2(x, fr.center().y - 10.0), vec2(g.size().x + 12.0, 20.0));
                    keycap(p, kr, g, t.surface, t.ink2, 5.0);
                    x = kr.right() + 22.0 + put(p, pos2(kr.right() + 6.0, fr.center().y), p.layout_no_wrap(l.into(), rg(12.0), t.ink3), t.ink3);
                }
            });
        if enter { chosen = items.get(pal.sel).cloned(); }
        if let Some(it) = chosen { self.actions.push(match it.kind { PalKind::Act(a) => a, PalKind::Task(i) => Action::RevealTask(i) }); return; }
        if !modal.should_close() { self.palette = Some(pal); }
    }

    // --- toast & update card ---

    pub fn toast(&mut self, ctx: &Context) {
        let (t, now) = (th(), ctx.input(|i| i.time));
        if self.status != self.toast_text || self.offer_undo { (self.toast_text, self.toast_at, self.toast_undo) = (self.status.clone(), now, std::mem::take(&mut self.offer_undo)); }
        let (life, age) = (if self.toast_undo { 8.0 } else { 5.0 }, now - self.toast_at);
        if self.toast_text.is_empty() || self.toast_text == "Ready" || age > life { return; }
        ctx.request_repaint();
        let (alpha, rise) = (if age > life - 0.4 { ((life - age) / 0.4) as f32 } else if age < 0.15 { (age / 0.15) as f32 } else { 1.0 }, if age < 0.15 { (1.0 - (age / 0.15) as f32) * 10.0 } else { 0.0 });
        let (screen, p, low) = (ctx.content_rect(), ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("toast"))), self.toast_text.to_lowercase());
        let (ic, ic_col) = if ["warning", "isn't", "can't", "loop"].iter().any(|w| low.contains(w)) { (Icon::Alert, t.warn) } else if low.contains("saved") || ["opened", "linked", "exported"].iter().any(|w| low.starts_with(w)) { (Icon::Check, t.success) } else { (Icon::Info, t.accent_ink) };
        let (bg, fg, undo_w) = (if t.dark { t.raised } else { t.ink }, if t.dark { t.ink } else { t.surface }, if self.toast_undo { 76.0 } else { 0.0 });
        let g = p.layout(self.toast_text.clone(), md(13.5), fg, 560.0f32.min(screen.width() - 86.0 - undo_w));
        let size = g.size() + vec2(62.0 + undo_w, 24.0);
        let r = Rect::from_center_size(pos2(screen.center().x + self.sidebar_width() / 2.0, screen.bottom() - 36.0 - size.y / 2.0 + rise), size);
        p.add(epaint::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha((60.0 * alpha) as u8) }.as_shape(r, CornerRadius::same(12)));
        p.rect(r, 12.0, bg.gamma_multiply(alpha), Stroke::new(1.0, if t.dark { t.line_strong.gamma_multiply(alpha) } else { Color32::TRANSPARENT }), StrokeKind::Inside);
        let ic_c = pos2(r.left() + 24.0, r.center().y);
        p.circle_filled(ic_c, 11.0, ic_col.gamma_multiply(alpha * 0.2)); icon(&p, ic, ic_c, 13.0, ic_col.gamma_multiply(alpha));
        put(&p, pos2(r.left() + 44.0, r.center().y), g, fg.gamma_multiply(alpha));
        if self.toast_undo {
            let br = Rect::from_min_max(pos2(r.right() - undo_w - 6.0, r.top() + 6.0), pos2(r.right() - 6.0, r.bottom() - 6.0));
            let (mut clicked, mut hovered) = (false, false);
            Area::new(Id::new("toast_undo")).order(Order::Tooltip).fixed_pos(br.min).show(ctx, |ui| { let (_, resp) = ui.allocate_exact_size(br.size(), Sense::click()); (hovered, clicked) = (resp.hovered(), resp.clicked()); });
            if hovered { p.rect_filled(br, 8.0, fg.gamma_multiply(alpha * 0.12)); self.toast_at = now - 1.0; }
            p.text(br.center(), Align2::CENTER_CENTER, "Undo", sb(13.5), t.accent_ink.gamma_multiply(alpha));
            if clicked { self.actions.push(Action::Undo); self.toast_undo = false; self.toast_at = now - life; }
        }
    }

    pub fn update_card(&mut self, ctx: &Context) {
        use crate::update::{Phase, CURRENT};
        if self.dialog.is_some() || self.palette.is_some() { return; }
        let (t, mut buttons, mut progress, mut closable) = (th(), Vec::<(&str, Btn, Action)>::new(), None, true);
        let (ic, ic_col, title, body) = match self.updater.phase() {
            Phase::Idle | Phase::Checking => return,
            Phase::Downloading { version, got, total } => {
                closable = false; progress = Some(if total > 0 { (got as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 });
                let mb = |b: u64| b as f64 / 1_048_576.0;
                (Icon::Download, t.accent, format!("Downloading PlanDeck {version}"), if total > 0 { format!("{:.1} of {:.1} MB", mb(got), mb(total)) } else { format!("{:.1} MB", mb(got)) })
            }
            Phase::Installed(r) => { buttons.extend([("Restart now", Btn::Primary, Action::RestartToUpdate), ("Later", Btn::Ghost, Action::DismissUpdate), ("What's new", Btn::Ghost, Action::OpenUpdatePage)]); (Icon::Sparkle, t.success, format!("PlanDeck {} is ready", r.version), format!("Restart PlanDeck to start using the new version.{}", if self.dirty { " You'll be asked to save your changes first." } else { "" })) }
            Phase::Available(r) => { buttons.extend([if r.can_install { ("Update", Btn::Primary, Action::InstallUpdate) } else { ("Download", Btn::Primary, Action::OpenUpdatePage) }, ("Skip this version", Btn::Ghost, Action::SkipUpdate)]); (Icon::Download, t.accent, format!("PlanDeck {} is available", r.version), format!("You have version {CURRENT}.")) }
            Phase::Failed { msg, .. } => { buttons.push(("Download it yourself", Btn::Primary, Action::OpenUpdatePage)); (Icon::Alert, t.warn, "Couldn't update PlanDeck".into(), msg) }
        };
        Area::new(Id::new("update_card")).order(Order::Foreground).anchor(Align2::RIGHT_BOTTOM, vec2(-PAD, -PAD)).show(ctx, |ui| {
            floating_frame(12.0, 14, 10, 30, (150, 34)).show(ui, |ui| {
                let p = ui.painter().clone();
                let (tg, bg) = (p.layout(title.clone(), sb(14.0), t.ink, 272.0 - if closable { 24.0 } else { 0.0 }), p.layout(body.clone(), rg(12.5), t.ink2, 272.0));
                let (th_, bh) = (tg.size().y, bg.size().y);
                let (r, _) = ui.allocate_exact_size(vec2(316.0, th_ + 4.0 + bh + if progress.is_some() { 14.0 } else { 0.0 } + if buttons.is_empty() { 0.0 } else { 44.0 }), Sense::hover());
                let (ic_c, x) = (pos2(r.left() + 14.0, r.top() + 12.0), r.left() + 44.0);
                p.circle_filled(ic_c, 14.0, ic_col.gamma_multiply(0.16)); icon(&p, ic, ic_c, 15.0, ic_col);
                p.galley(pos2(x, r.top()), tg, t.ink); p.galley(pos2(x, r.top() + th_ + 4.0), bg, t.ink2);
                if closable && draw_button(ui, Rect::from_center_size(pos2(r.right() - 10.0, r.top() + 9.0), vec2(24.0, 24.0)), Id::new("update_close"), Btn::Ghost, Some(Icon::Close), "", true, false).on_hover_text("Hide").clicked() { self.actions.push(Action::DismissUpdate); }
                if let Some(f) = progress { let y = r.top() + th_ + 4.0 + bh; progress_bar(&p, Rect::from_min_max(pos2(x, y + 8.0), pos2(r.right(), y + 14.0)), f, t.line, t.accent, 0.0, true); ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
                let mut bx = x;
                for (k, (l, kind, act)) in buttons.iter().enumerate() {
                    let bw = button_width_sized(&p, None, l, 30.0, BTN_FONT);
                    if bx + bw > r.right() + 1.0 { break; }
                    if draw_button(ui, Rect::from_min_size(pos2(bx, r.bottom() - 30.0), vec2(bw, 30.0)), Id::new(("update_btn", k)), *kind, None, l, true, false).clicked() { self.actions.push(act.clone()); }
                    bx += bw + 6.0;
                }
            });
        });
    }
}

// --- Menu row builders ---

enum RowLead<'a> { None, Icon(Icon), Avatar(&'a str) }
impl From<Option<Icon>> for RowLead<'_> { fn from(v: Option<Icon>) -> Self { v.map_or(Self::None, Self::Icon) } }
enum RowTrail<'a> { Key(&'a str), Check, Count(usize, bool), Switch(bool), Trash(usize) }

fn heading(ui: &mut Ui, text: &str) { let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover()); caps(ui.painter(), pos2(r.left() + 10.0, r.center().y + 3.0), &text.to_uppercase(), th().ink3); }
fn separator(ui: &mut Ui) { let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 11.0), Sense::hover()); ui.painter().line_segment([pos2(r.left() + 4.0, r.center().y), pos2(r.right() - 4.0, r.center().y)], Stroke::new(1.0, th().line)); }
fn menu_note(ui: &mut Ui, h: f32, lines: &[(f32, &str, f32)]) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    for &(dy, text, size) in lines { ui.painter().text(pos2(r.left() + 12.0, r.top() + dy), Align2::LEFT_CENTER, text, rg(size), th().ink3); }
}

fn menu_row(ui: &mut Ui, lead: RowLead<'_>, label: &str, trail: RowTrail<'_>, enabled: bool, danger: bool) -> (bool, bool) {
    let (t, checked) = (th(), matches!(trail, RowTrail::Check | RowTrail::Count(_, true)));
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if matches!(trail, RowTrail::Count(..)) { 34.0 } else { 32.0 }), Sense::click());
    let (p, cy) = (ui.painter(), r.center().y);
    if checked { p.rect_filled(r, 7.0, t.accent_soft); } else if resp.hovered() && enabled { p.rect_filled(r, 7.0, if danger { t.danger_soft } else { t.hover }); }
    let (col, ic_col) = if !enabled { (t.ink3, t.ink3) } else if danger { (t.danger, t.danger) } else if checked { (t.accent_ink, t.accent) } else { (t.ink, t.ink2) };
    match lead { RowLead::Icon(i) => icon(p, i, pos2(r.left() + 18.0, cy), 14.0, ic_col), RowLead::Avatar(n) => avatar(p, pos2(r.left() + 18.0, cy), 10.0, n), RowLead::None => {} }
    match trail {
        RowTrail::Count(_, on) => { put(p, pos2(r.left() + 36.0, cy), trunc(p, label, rg(13.5), col, r.width() - if on { 88.0 } else { 70.0 }), col); }
        RowTrail::Trash(_) => { put(p, pos2(r.left() + 36.0, cy), trunc(p, label, rg(13.5), col, r.width() - 74.0), col); }
        _ => { p.text(pos2(r.left() + if matches!(trail, RowTrail::Switch(_)) { 12.0 } else { 36.0 }, cy), Align2::LEFT_CENTER, label, rg(13.5), col); }
    }
    let mut aux = false;
    match trail {
        RowTrail::Key(k) if !k.is_empty() => { p.text(pos2(r.right() - 10.0, cy), Align2::RIGHT_CENTER, k, md(11.5), t.ink3); }
        RowTrail::Check => check_mark(p, pos2(r.right() - 16.0, cy), 4.5, Stroke::new(1.8, t.accent)),
        RowTrail::Count(n, on) => { p.text(pos2(r.right() - if on { 34.0 } else { 10.0 }, cy), Align2::RIGHT_CENTER, n.to_string(), md(11.5), t.ink3); if on { check_mark(p, pos2(r.right() - 16.0, cy), 4.5, Stroke::new(1.8, t.accent)); } }
        RowTrail::Switch(on) => toggle_switch(p, pos2(r.right() - 24.0, cy), on),
        RowTrail::Trash(k) => {
            let tr = Rect::from_center_size(pos2(r.right() - 17.0, cy), vec2(28.0, 28.0));
            let del = ui.interact(tr, Id::new(("delete_view", k)), Sense::click());
            if del.hovered() { ui.painter().rect_filled(tr, 6.0, t.danger_soft); }
            icon(ui.painter(), Icon::Trash, tr.center(), 13.0, if del.hovered() { t.danger } else { t.ink3 });
            aux = del.clicked();
        }
        RowTrail::Key(_) => {}
    }
    (enabled && resp.clicked(), aux)
}

fn menu_pick(ui: &mut Ui, ic: Option<Icon>, label: &str, checked: bool) -> bool { menu_row(ui, ic.into(), label, if checked { RowTrail::Check } else { RowTrail::Key("") }, true, false).0 }
fn menu_switch(ui: &mut Ui, label: &str, on: bool) -> bool { menu_row(ui, RowLead::None, label, RowTrail::Switch(on), true, false).0 }
fn menu_person(ui: &mut Ui, who: Option<&str>, label: &str, n: usize, checked: bool) -> bool { menu_row(ui, who.map_or(RowLead::Icon(Icon::People), RowLead::Avatar), label, RowTrail::Count(n, checked), true, false).0 }

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    #[test]
    fn a_24_hour_task_is_overdue_the_day_after_it_ends() {
        // Mon 5 and Tue 6, ending Wednesday 00:00
        let mut app = crate::chart::test_app(crate::chart::round_the_clock(&[("Pour", 2)]));
        app.today = NaiveDate::from_ymd_opt(2026, 1, 6).unwrap();
        assert_eq!((app.stats().overdue, app.stats().due_soon), (0, 1));
        app.today = NaiveDate::from_ymd_opt(2026, 1, 7).unwrap();
        assert_eq!(app.stats().overdue, 1);
    }

    #[test]
    fn the_problem_count_follows_the_plan() {
        let ctx = egui::Context::default();
        let mut app = crate::chart::test_app_in(&ctx, crate::chart::round_the_clock(&[("Pour", 2)]));
        app.today = NaiveDate::from_ymd_opt(2026, 1, 6).unwrap();
        assert_eq!(app.issue_count(&ctx), app.issues().len());
        app.today = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        assert_eq!(app.issue_count(&ctx), app.issues().len());
        assert!(app.issue_count(&ctx) > 0);
        app.proj.set_percent(0, 100);
        app.changed();
        assert_eq!(app.issue_count(&ctx), 0);
    }
}
