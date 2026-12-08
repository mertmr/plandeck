//! The window chrome: sidebar navigation, top bar with search, the contextual toolbar,
//! project summary cards, the command palette, pop-up menus and notifications.
//! Also the fonts and shared drawing helpers (buttons, avatars, text).

use crate::app::*;
use crate::icons::{draw as icon, Icon};
use crate::model::*;
use crate::theme::ThemeMode;
use chrono::{Datelike, NaiveDateTime};
use egui::text::{LayoutJob, TextWrapping};
use egui::*;
use std::sync::Arc;

pub const SIDEBAR_W: f32 = 236.0;
/// Collapsed sidebar width; on macOS it also has to hold the three traffic-light buttons.
pub const SIDEBAR_MIN: f32 = if cfg!(target_os = "macos") { 76.0 } else { 64.0 };
pub const TOPBAR_H: f32 = 72.0;
/// The top bar on a phone: one row of buttons with the title and a short meta line.
pub const TOPBAR_H_COMPACT: f32 = 64.0;
/// Narrower than this (a phone), the layout is compact: the sidebar becomes a drawer.
pub const COMPACT_W: f32 = 700.0;
/// Shorter than this (a phone on its side) the layout is compact too.
pub const COMPACT_H: f32 = 500.0;
pub const TOOLBAR_H: f32 = 52.0;
pub const SUMMARY_H: f32 = 104.0;
/// Space between the window edge and the content card.
pub const PAD: f32 = 16.0;
pub const CARD_R: f32 = 12.0;
/// Extra room at the top of the sidebar for the macOS traffic-light buttons, which sit
/// over the content because the window has no title bar.
pub const TITLEBAR_INSET: f32 = if cfg!(target_os = "macos") { 14.0 } else { 0.0 };

/// Lets an empty header area stand in for the missing title bar: dragging it moves the
/// window and double-clicking it zooms. Call before laying out the area's widgets so they
/// stay clickable on top of it.
pub fn window_drag_area(ui: &Ui, rect: Rect, id: &str) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let resp = ui.interact(rect, Id::new(("window_drag", id)), Sense::click_and_drag());
    if resp.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if resp.double_clicked() {
        let maxed = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maxed));
    }
}

/// Shortcut labels are written the macOS way ("⇧⌘S"). On Windows and Linux they read
/// "Ctrl+Shift+S": ⌘ (egui's COMMAND) and ⌃ are Ctrl there, ⌥ is Alt and ⇧ is Shift.
pub fn keys(s: &str) -> String {
    if cfg!(target_os = "macos") || crate::storage::on_mac() {
        s.to_string()
    } else {
        keys_for_pc(s)
    }
}

fn keys_for_pc(s: &str) -> String {
    let mut out = String::new();
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    for ch in s.chars() {
        match ch {
            '⌘' | '⌃' => ctrl = true,
            '⌥' => alt = true,
            '⇧' => shift = true,
            _ => {
                for (on, name) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
                    if on {
                        out.push_str(name);
                    }
                }
                (ctrl, alt, shift) = (false, false, false);
                out.push(ch);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Fonts and text
// ---------------------------------------------------------------------------

pub fn install_fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let add = |f: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add(&mut f, "inter", crate::pdf::REGULAR_TTF);
    add(&mut f, "inter-md", crate::pdf::MEDIUM_TTF);
    add(&mut f, "inter-sb", crate::pdf::BOLD_TTF);
    add(&mut f, "inter-display", crate::pdf::DISPLAY_TTF);
    // egui's own fonts (desktop only) stay as fallbacks for symbols and emoji
    let rest = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fam = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(rest.iter().cloned());
        v
    };
    f.families.insert(FontFamily::Proportional, fam("inter"));
    f.families.insert(FontFamily::Name("medium".into()), fam("inter-md"));
    f.families.insert(FontFamily::Name("semibold".into()), fam("inter-sb"));
    f.families.insert(FontFamily::Name("display".into()), fam("inter-display"));
    // The web build leaves egui's fonts out to keep the download small, so
    // monospace text falls back to Inter there.
    let mono = f.families.entry(FontFamily::Monospace).or_default();
    if mono.is_empty() {
        mono.push("inter".into());
    }
    ctx.set_fonts(f);
}

/// Semibold font.
pub fn sb(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn md(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn rg(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Single-line text cut with "…" when wider than `max_w`.
pub fn trunc(p: &Painter, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(max_w.max(4.0));
    p.layout_job(job)
}

/// Draw a galley vertically centred at `left_center`; returns its width.
pub fn put(p: &Painter, left_center: Pos2, g: Arc<Galley>, color: Color32) -> f32 {
    let w = g.size().x;
    p.galley(pos2(left_center.x, left_center.y - g.size().y / 2.0), g, color);
    w
}

/// Text with wide letter spacing, for small section labels.
pub fn caps(p: &Painter, pos: Pos2, text: &str, color: Color32) {
    let mut job = LayoutJob::default();
    for ch in text.chars() {
        job.append(&ch.to_string(), 0.0, TextFormat { font_id: sb(10.5), color, extra_letter_spacing: 0.9, ..Default::default() });
    }
    let g = p.layout_job(job);
    p.galley(pos2(pos.x, pos.y - g.size().y / 2.0), g, color);
}

// ---------------------------------------------------------------------------
// People
// ---------------------------------------------------------------------------

pub fn initials_of(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut s = String::new();
    if let Some(w) = words.first() {
        s.extend(w.chars().next());
    }
    if words.len() > 1 {
        s.extend(words.last().unwrap().chars().next());
    }
    s.to_uppercase()
}

pub fn avatar_color(name: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let base = phase((h % 8) as usize);
    if th().dark {
        mix(base, Color32::BLACK, 0.15)
    } else {
        base
    }
}

/// Round avatar with initials and a ring in the surface colour, so stacked avatars separate.
pub fn avatar(p: &Painter, c: Pos2, r: f32, name: &str) {
    p.circle_filled(c, r + 1.5, th().surface);
    p.circle_filled(c, r, avatar_color(name));
    p.text(c + vec2(0.0, 0.3), Align2::CENTER_CENTER, initials_of(name), sb(r * 0.74), Color32::WHITE);
}

/// Floating card above an avatar naming the people it stands for: a dark (light in dark
/// mode) bubble with a little arrow pointing at the avatar. One name for a single avatar,
/// a list with avatars for a "+N" bubble.
pub fn people_tip(ctx: &Context, anchor: Pos2, anchor_r: f32, names: &[String]) {
    if names.is_empty() {
        return;
    }
    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("people_tip")));
    let bg = th().ink;
    let fg = th().surface;
    let list = names.len() > 1;
    let (pad_x, pad_y, line_h, ar) = (12.0, 7.0, 26.0, 9.0);
    let galleys: Vec<_> = names.iter().map(|n| p.layout_no_wrap(n.clone(), md(13.5), fg)).collect();
    let text_w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let text_x = if list { ar * 2.0 + 8.0 } else { 0.0 };
    let h = if list { pad_y * 2.0 + line_h * names.len() as f32 } else { pad_y * 2.0 + galleys[0].size().y };
    let size = vec2(pad_x * 2.0 + text_x + text_w, h);
    let arrow = 6.0;
    let screen = ctx.content_rect().shrink(6.0);
    let mut card = Rect::from_min_size(pos2(anchor.x - size.x / 2.0, anchor.y - anchor_r - arrow - 4.0 - size.y), size);
    let below = card.top() < screen.top();
    if below {
        card = card.translate(vec2(0.0, size.y + (anchor_r + arrow + 4.0) * 2.0));
    }
    let dx = (screen.left() - card.left()).max(0.0) + (screen.right() - card.right()).min(0.0);
    card = card.translate(vec2(dx, 0.0));

    shadow(&p, card, 8.0, 18, 4);
    p.rect_filled(card, 8.0, bg);
    let ax = anchor.x.clamp(card.left() + 12.0, card.right() - 12.0);
    let tri = if below {
        vec![pos2(ax - arrow, card.top()), pos2(ax + arrow, card.top()), pos2(ax, card.top() - arrow)]
    } else {
        vec![pos2(ax - arrow, card.bottom()), pos2(ax + arrow, card.bottom()), pos2(ax, card.bottom() + arrow)]
    };
    p.add(Shape::convex_polygon(tri, bg, Stroke::NONE));

    for (k, (g, name)) in galleys.into_iter().zip(names).enumerate() {
        if list {
            let cy = card.top() + pad_y + line_h * (k as f32 + 0.5);
            let c = pos2(card.left() + pad_x + ar, cy);
            p.circle_filled(c, ar, avatar_color(name));
            p.text(c + vec2(0.0, 0.3), Align2::CENTER_CENTER, initials_of(name), sb(ar * 0.74), Color32::WHITE);
            p.galley(pos2(card.left() + pad_x + text_x, cy - g.size().y / 2.0), g, fg);
        } else {
            p.galley(pos2(card.left() + pad_x, card.center().y - g.size().y / 2.0), g, fg);
        }
    }
}

/// Small "v" chevron.
pub fn chevron_down(p: &Painter, c: Pos2, s: f32, color: Color32) {
    p.add(Shape::line(vec![pos2(c.x - s, c.y - s * 0.5), pos2(c.x, c.y + s * 0.5), pos2(c.x + s, c.y - s * 0.5)], Stroke::new(1.5, color)));
}

pub fn chevron_right(p: &Painter, c: Pos2, s: f32, color: Color32) {
    p.add(Shape::line(vec![pos2(c.x - s * 0.5, c.y - s), pos2(c.x + s * 0.5, c.y), pos2(c.x - s * 0.5, c.y + s)], Stroke::new(1.5, color)));
}

pub fn check_mark(p: &Painter, c: Pos2, s: f32, stroke: Stroke) {
    p.add(Shape::line(vec![pos2(c.x - s, c.y), pos2(c.x - s * 0.3, c.y + s * 0.7), pos2(c.x + s, c.y - s * 0.65)], stroke));
}

/// Progress ring; `frac` from 0 to 1.
pub fn ring(p: &Painter, c: Pos2, r: f32, w: f32, frac: f32, color: Color32) {
    p.circle_stroke(c, r, Stroke::new(w, th().line));
    let frac = frac.clamp(0.0, 1.0);
    if frac > 0.0 {
        let n = (64.0 * frac).ceil().max(2.0) as usize;
        let a0 = -std::f32::consts::FRAC_PI_2;
        let pts: Vec<Pos2> = (0..=n).map(|k| {
            let a = a0 + std::f32::consts::TAU * frac * k as f32 / n as f32;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        }).collect();
        let (first, last) = (pts[0], pts[pts.len() - 1]);
        p.add(Shape::line(pts, Stroke::new(w, color)));
        p.circle_filled(first, w / 2.0, color);
        p.circle_filled(last, w / 2.0, color);
    }
}

/// Soft drop shadow under a rounded rectangle.
pub fn shadow(p: &Painter, r: Rect, radius: f32, blur: u8, y: i8) {
    let s = epaint::Shadow { offset: [0, y], blur, spread: 0, color: th().shadow };
    p.add(s.as_shape(r, CornerRadius::same(radius as u8)));
}

/// Little rounded label ("pill").
pub fn pill(p: &Painter, left_center: Pos2, text: &str, font: FontId, fill: Color32, ink: Color32) -> Rect {
    let g = p.layout_no_wrap(text.to_string(), font, ink);
    let r = Rect::from_min_size(pos2(left_center.x, left_center.y - 11.0), vec2(g.size().x + 16.0, 22.0));
    p.rect_filled(r, 11.0, fill);
    p.galley(pos2(r.left() + 8.0, left_center.y - g.size().y / 2.0), g, ink);
    r
}

/// Fill the corners outside a rounded rectangle with `bg`, so square content drawn inside
/// looks clipped to the rounded shape.
pub fn mask_corners(p: &Painter, r: Rect, rad: f32, bg: Color32) {
    let mut mesh = epaint::Mesh::default();
    let corners = [
        (r.left_top(), pos2(r.left() + rad, r.top() + rad), std::f32::consts::PI),
        (r.right_top(), pos2(r.right() - rad, r.top() + rad), std::f32::consts::PI * 1.5),
        (r.right_bottom(), pos2(r.right() - rad, r.bottom() - rad), 0.0),
        (r.left_bottom(), pos2(r.left() + rad, r.bottom() - rad), std::f32::consts::FRAC_PI_2),
    ];
    for (corner, c, a0) in corners {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, bg);
        let n = 8;
        for k in 0..=n {
            let a = a0 + std::f32::consts::FRAC_PI_2 * k as f32 / n as f32;
            mesh.colored_vertex(pos2(c.x + rad * a.cos(), c.y + rad * a.sin()), bg);
        }
        for k in 0..n {
            mesh.add_triangle(base, base + 1 + k, base + 2 + k);
        }
    }
    p.add(Shape::mesh(mesh));
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Btn {
    Primary,
    Soft,
    Ghost,
    Outline,
}

/// Text size of ordinary buttons.
pub const BTN_FONT: f32 = 13.5;
/// Text size of the bigger buttons in the toolbar above each view.
pub const TOOLBAR_FONT: f32 = 15.0;

/// `button_width` for a button whose label is `size` points.
pub fn button_width_sized(p: &Painter, icon: Option<Icon>, label: &str, h: f32, size: f32) -> f32 {
    if label.is_empty() {
        return h;
    }
    let k = size / BTN_FONT;
    let tw = p.layout_no_wrap(label.to_string(), md(size), Color32::WHITE).size().x;
    // 12 px padding on both sides; the icon takes 22 px (15 px glyph and a gap) before the text.
    tw + if icon.is_some() { 46.0 * k } else { 24.0 * k }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_button(ui: &mut Ui, rect: Rect, id: Id, kind: Btn, ic: Option<Icon>, label: &str, enabled: bool, active: bool) -> Response {
    draw_button_sized(ui, rect, id, kind, ic, label, enabled, active, BTN_FONT)
}

/// `draw_button` with the label at `size` points; padding and icon grow with it.
#[allow(clippy::too_many_arguments)]
pub fn draw_button_sized(ui: &mut Ui, rect: Rect, id: Id, kind: Btn, ic: Option<Icon>, label: &str, enabled: bool, active: bool, size: f32) -> Response {
    let k = size / BTN_FONT;
    let t = th();
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let hov = enabled && resp.hovered();
    let down = hov && resp.is_pointer_button_down_on();
    let (fill, ink, stroke) = match kind {
        Btn::Primary => {
            let f = if !enabled { mix(t.accent, t.surface, 0.55) } else if down { deepen(t.accent) } else if hov { t.accent_hover } else { t.accent };
            (f, t.on_accent, Stroke::NONE)
        }
        Btn::Soft => {
            let f = if hov { mix(t.accent_soft, t.accent, 0.12) } else { t.accent_soft };
            (f, t.accent_ink, Stroke::NONE)
        }
        Btn::Ghost => {
            let f = if active { t.accent_soft } else if hov { t.hover } else { Color32::TRANSPARENT };
            (f, if active { t.accent_ink } else { t.ink2 }, Stroke::NONE)
        }
        Btn::Outline => {
            let f = if hov { t.hover } else { t.surface };
            (f, t.ink, Stroke::new(1.0, if hov { t.line_strong } else { t.line }))
        }
    };
    let ink = if enabled { ink } else { mix(ink, t.surface, 0.55) };
    if kind == Btn::Primary && enabled {
        shadow(p, rect, 8.0, 6, 1);
    }
    p.rect(rect, 8.0, fill, stroke, StrokeKind::Inside);
    let hover_ink = if hov && kind == Btn::Ghost && !active { t.ink } else { ink };
    if label.is_empty() {
        if let Some(i) = ic {
            icon(p, i, rect.center(), 16.0 * k, hover_ink);
        }
    } else {
        let mut x = rect.left() + 12.0 * k;
        if let Some(i) = ic {
            icon(p, i, pos2(x + 7.0 * k, rect.center().y), 15.0 * k, hover_ink);
            x += 22.0 * k;
        }
        p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, md(size), hover_ink);
    }
    if hov {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Lays buttons out from both ends of a bar.
pub struct Row {
    pub l: f32,
    pub r: f32,
    pub top: f32,
    pub h: f32,
    /// Text size of the buttons in this row.
    pub font: f32,
}

impl Row {
    #[allow(clippy::too_many_arguments)]
    pub fn left(&mut self, ui: &mut Ui, id: &str, kind: Btn, ic: Option<Icon>, label: &str, enabled: bool, active: bool) -> Response {
        let w = self.width(ui.painter(), ic, label);
        let r = Rect::from_min_size(pos2(self.l, self.top), vec2(w, self.h));
        self.l += w + 4.0;
        draw_button_sized(ui, r, Id::new(("btn", id)), kind, ic, label, enabled, active, self.font)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn right(&mut self, ui: &mut Ui, id: &str, kind: Btn, ic: Option<Icon>, label: &str, enabled: bool, active: bool) -> Response {
        let w = self.width(ui.painter(), ic, label);
        let r = Rect::from_min_size(pos2(self.r - w, self.top), vec2(w, self.h));
        self.r -= w + 4.0;
        draw_button_sized(ui, r, Id::new(("btn", id)), kind, ic, label, enabled, active, self.font)
    }
    /// Width of a button in this row, including the gap after it.
    pub fn width(&self, p: &Painter, ic: Option<Icon>, label: &str) -> f32 {
        button_width_sized(p, ic, label, self.h, self.font)
    }
    pub fn divider_left(&mut self, ui: &Ui) {
        self.l += 6.0;
        let x = self.l;
        ui.painter().line_segment([pos2(x, self.top + 7.0), pos2(x, self.top + self.h - 7.0)], Stroke::new(1.0, th().line_strong));
        self.l += 10.0;
    }
    pub fn divider_right(&mut self, ui: &Ui) {
        self.r -= 6.0;
        let x = self.r;
        ui.painter().line_segment([pos2(x, self.top + 7.0), pos2(x, self.top + self.h - 7.0)], Stroke::new(1.0, th().line_strong));
        self.r -= 10.0;
    }
    pub fn text_right(&mut self, ui: &Ui, text: &str, font: FontId, color: Color32, min_w: f32) {
        let g = ui.painter().layout_no_wrap(text.to_string(), font, color);
        let w = g.size().x.max(min_w);
        let x = self.r - w + (w - g.size().x) / 2.0;
        ui.painter().galley(pos2(x, self.top + self.h / 2.0 - g.size().y / 2.0), g, color);
        self.r -= w + 4.0;
    }
}

fn logo(p: &Painter, c: Pos2, s: f32) {
    let t = th();
    let r = Rect::from_center_size(c, vec2(s, s));
    p.rect_filled(r, s * 0.28, t.accent);
    // three staggered bars – a tiny timeline / a deck of cards
    let k = s / 30.0;
    let bar = |x0: f32, y: f32, w: f32, a: u8| {
        let rr = Rect::from_min_size(pos2(r.left() + x0 * k, r.top() + y * k), vec2(w * k, 4.6 * k));
        p.rect_filled(rr, 2.3 * k, Color32::from_white_alpha(a));
    };
    bar(6.0, 7.5, 12.0, 255);
    bar(10.0, 12.8, 13.0, 215);
    bar(14.0, 18.1, 10.0, 170);
}

// ---------------------------------------------------------------------------
// Project numbers for the summary cards
// ---------------------------------------------------------------------------

pub struct Stats {
    pub total: usize,
    pub done: usize,
    pub active: usize,
    pub overdue: usize,
    pub due_soon: usize,
    pub critical: usize,
    pub pct: f32,
    pub cost: f64,
    pub work: f64,
    pub start: NaiveDateTime,
    pub finish: NaiveDateTime,
    pub over_people: Vec<String>,
}

// ---------------------------------------------------------------------------
// Command palette
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Palette {
    pub query: String,
    pub sel: usize,
    pub focused: bool,
}

#[derive(Clone)]
enum PalKind {
    Act(Action),
    Task(usize),
}

#[derive(Clone)]
struct PalItem {
    group: &'static str,
    label: String,
    detail: String,
    icon: Icon,
    kind: PalKind,
}

fn fuzzy(hay: &str, q: &str) -> Option<i32> {
    if q.is_empty() {
        return Some(0);
    }
    let h = hay.to_lowercase();
    if let Some(p) = h.find(q) {
        let word_start = p == 0 || h[..p].ends_with(' ');
        return Some(1000 - p as i32 + if word_start { 200 } else { 0 });
    }
    let mut it = h.chars();
    let mut gaps = 0;
    for qc in q.chars() {
        let mut found = false;
        for hc in it.by_ref() {
            if hc == qc {
                found = true;
                break;
            }
            gaps += 1;
        }
        if !found {
            return None;
        }
    }
    Some(300 - gaps.min(250))
}

// ---------------------------------------------------------------------------
// The chrome
// ---------------------------------------------------------------------------

/// Views in the sidebar: (view, label, icon).
pub const NAV: [(View, &str, Icon); 7] = [
    (View::Grid, "Grid", Icon::Grid),
    (View::Board, "Board", Icon::Board),
    (View::Gantt, "Timeline", Icon::Timeline),
    (View::Tracking, "Tracking", Icon::Tracking),
    (View::TaskSheet, "Sheet", Icon::Sheet),
    (View::Calendar, "Calendar", Icon::Calendar),
    (View::Network, "Network", Icon::Network),
];

/// Views shown in Simple mode (the others are Microsoft Project's more technical views).
pub fn view_in_simple(v: View) -> bool {
    !matches!(v, View::Tracking | View::TaskSheet | View::Network)
}

pub fn view_title(v: View) -> (&'static str, Icon) {
    match v {
        View::Resources => ("People", Icon::People),
        View::Workload => ("Workload", Icon::Chart),
        View::Assistant => ("Assistant", Icon::Chat),
        _ => NAV.iter().find(|n| n.0 == v).map(|n| (n.1, n.2)).unwrap_or(("Grid", Icon::Grid)),
    }
}

/// Remembers where a sidebar item is for the first-run tips, but only while it can be seen
/// in the scrolling list; the item the current tip points at is scrolled into view instead.
fn nav_anchor(ui: &Ui, anchors: &mut std::collections::HashMap<&'static str, Rect>, tip: Option<&str>, key: &'static str, r: Rect) {
    let visible = ui.clip_rect().contains_rect(r);
    if tip == Some(key) {
        if !visible {
            ui.scroll_to_rect(r, None);
        }
        anchors.insert(key, r);
    } else if visible {
        anchors.insert(key, r);
    }
}

impl PlanApp {
    /// The sidebar shows only icons (never in the phone drawer, which has room for names).
    pub fn sidebar_collapsed(&self) -> bool {
        self.prefs.sidebar_collapsed && !self.compact
    }

    pub fn sidebar_width(&self) -> f32 {
        if self.compact {
            // a drawer over the page, not beside it
            0.0
        } else if self.sidebar_collapsed() {
            SIDEBAR_MIN
        } else {
            SIDEBAR_W
        }
    }

    pub fn stats(&self) -> Stats {
        let p = &self.proj;
        let mut s = Stats {
            total: 0,
            done: 0,
            active: 0,
            overdue: 0,
            due_soon: 0,
            critical: 0,
            pct: 0.0,
            cost: 0.0,
            work: 0.0,
            start: p.start_moment(),
            finish: p.finish_date(),
            over_people: p.resources.iter().filter(|r| r.overallocated).map(|r| r.name.clone()).collect(),
        };
        let (mut wsum, mut wdone) = (0.0f64, 0.0f64);
        for t in p.tasks.iter().filter(|t| !t.summary) {
            s.total += 1;
            if t.percent >= 100 {
                s.done += 1;
            } else {
                if t.percent > 0 {
                    s.active += 1;
                }
                let fd = crate::report::finish_day(t.start, t.finish);
                if fd < self.today {
                    s.overdue += 1;
                } else if (fd - self.today).num_days() <= 7 {
                    s.due_soon += 1;
                }
                if t.critical {
                    s.critical += 1;
                }
            }
            let w = (t.duration as f64).max(60.0);
            wsum += w;
            wdone += w * t.percent as f64 / 100.0;
        }
        s.pct = if wsum > 0.0 { (wdone / wsum) as f32 } else { 0.0 };
        let roll = p.rollup_cost_work();
        for (i, t) in p.tasks.iter().enumerate() {
            if t.level == 1 || (i == 0) {
                if let Some(r) = roll.get(i) {
                    if t.level == 1 {
                        s.cost += r.0;
                        s.work += r.1;
                    }
                }
            }
        }
        s
    }

    pub fn date_range_text(&self) -> String {
        let s = self.proj.start_moment().date();
        let f = self.proj.finish_date().date();
        if s.year() == f.year() {
            format!("{} – {}, {}", s.format("%b %-d"), f.format("%b %-d"), f.year())
        } else {
            format!("{} – {}", s.format("%b %-d, %Y"), f.format("%b %-d, %Y"))
        }
    }

    // ---- sidebar ----

    pub fn sidebar(&mut self, ui: &mut Ui) {
        let t = th();
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, t.sidebar);
        p.line_segment([rect.right_top() + vec2(-0.5, 0.0), rect.right_bottom() + vec2(-0.5, 0.0)], Stroke::new(1.0, t.line));
        let collapsed = self.sidebar_collapsed();
        let pad = if collapsed { 12.0 } else { 14.0 };
        let (x0, x1) = (rect.left() + pad, rect.right() - pad);
        let top = rect.top() + TITLEBAR_INSET;
        window_drag_area(ui, Rect::from_min_max(rect.min, pos2(rect.right(), top + 58.0)), "sidebar");

        // brand
        let by = top + 36.0;
        if collapsed {
            let lr = Rect::from_center_size(pos2(rect.center().x, by), vec2(36.0, 36.0));
            logo(&p, lr.center(), 30.0);
            if ui.interact(lr, Id::new("logo"), Sense::click()).on_hover_text(keys("Expand the sidebar  (⌘\\)")).clicked() {
                self.actions.push(Action::ToggleSidebar);
            }
        } else {
            logo(&p, pos2(x0 + 15.0, by), 30.0);
            p.text(pos2(x0 + 40.0, by), Align2::LEFT_CENTER, "PlanDeck", display(17.0), t.ink);
            let cr = Rect::from_center_size(pos2(x1 - 14.0, by), vec2(28.0, 28.0));
            let (ic, tip) = if self.compact { (Icon::Close, "Close".to_string()) } else { (Icon::Sidebar, keys("Collapse the sidebar  (⌘\\)")) };
            if draw_button(ui, cr, Id::new("collapse"), Btn::Ghost, Some(ic), "", true, false).on_hover_text(tip).clicked() {
                self.actions.push(Action::ToggleSidebar);
            }
        }

        // primary action
        let mut y = top + 70.0;
        let nr = Rect::from_min_max(pos2(x0, y), pos2(x1, y + 36.0));
        let label = if collapsed { "" } else { "New task" };
        if draw_button(ui, nr, Id::new("new_task"), Btn::Primary, Some(Icon::Plus), label, true, false).on_hover_text(keys("Add a task above the selected one  (⌘I)")).clicked() {
            self.actions.push(Action::InsertTask);
        }
        self.anchors.insert("new_task", nr);
        y += 52.0;
        let simple = self.simple();

        // The views and project links scroll between the fixed header and footer when the
        // window is too short for them (with Simple mode off there are many more of them).
        let foot = rect.bottom() - 56.0;
        // collapsed, the footer's buttons stack upwards above its line
        let nav_bottom = if collapsed { foot - 35.0 } else { foot };
        let nav_rect = Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right() - 1.0, nav_bottom.max(y)));
        let mut nui = ui.new_child(UiBuilder::new().max_rect(nav_rect).id_salt("sidebar_nav"));
        nui.set_clip_rect(nav_rect.intersect(ui.clip_rect()));
        let tip_key = if self.prefs.tips_done { None } else { crate::easy::TIPS.get(self.tip_step).map(|t| t.0) };
        let out = ScrollArea::vertical().id_salt("sidebar_nav_scroll").auto_shrink([false, false]).show(&mut nui, |ui| {
            let p = ui.painter().clone();
            let y0 = ui.max_rect().top();
            let mut y = y0;
            let n_tasks = self.proj.tasks.iter().filter(|t| !t.summary).count();
            let over = self.proj.resources.iter().any(|r| r.overallocated);
            let nav_item = |ui: &mut Ui, y: &mut f32, id: &str, ic: Icon, label: &str, selected: bool, badge: Option<String>, dot: Option<Color32>, tip: &str| -> bool {
                let r = Rect::from_min_max(pos2(x0, *y), pos2(x1, *y + 34.0));
                *y += 36.0;
                let resp = ui.interact(r, Id::new(("nav", id)), Sense::click());
                let pp = ui.painter();
                if selected {
                    pp.rect_filled(r, 8.0, t.accent_soft);
                } else if resp.hovered() {
                    pp.rect_filled(r, 8.0, t.hover);
                }
                let ink = if selected { t.accent_ink } else if resp.hovered() { t.ink } else { t.ink2 };
                let ic_c = if collapsed { r.center() } else { pos2(r.left() + 18.0, r.center().y) };
                icon(pp, ic, ic_c, 16.0, if selected { t.accent } else { ink });
                if !collapsed {
                    pp.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, label, if selected { sb(13.5) } else { md(13.5) }, ink);
                    if let Some(b) = badge {
                        let g = pp.layout_no_wrap(b, md(11.5), if selected { t.accent_ink } else { t.ink3 });
                        let br = Rect::from_min_size(pos2(r.right() - 10.0 - g.size().x - 12.0, r.center().y - 9.0), vec2(g.size().x + 12.0, 18.0));
                        pp.rect_filled(br, 9.0, if selected { t.surface } else { t.chip });
                        pp.galley(pos2(br.left() + 6.0, br.center().y - g.size().y / 2.0), g, t.ink3);
                    }
                }
                if let Some(dc) = dot {
                    let c = if collapsed { r.center() + vec2(9.0, -8.0) } else { pos2(r.left() + 27.0, r.top() + 9.0) };
                    pp.circle_filled(c, 4.0, t.sidebar);
                    pp.circle_filled(c, 3.0, dc);
                }
                let resp = if collapsed { resp.on_hover_text(keys(tip)) } else { resp };
                resp.clicked()
            };

            if !collapsed {
                caps(&p, pos2(x0 + 6.0, y + 8.0), "VIEWS", t.ink3);
                y += 22.0;
            }
            for (k, (v, label, ic)) in NAV.iter().enumerate() {
                if simple && !view_in_simple(*v) {
                    continue;
                }
                let badge = if *v == View::Grid { Some(n_tasks.to_string()) } else { None };
                let tip = format!("{label}  (⌘{})", k + 1);
                let item_rect = Rect::from_min_max(pos2(x0, y), pos2(x1, y + 34.0));
                match v {
                    View::Board => nav_anchor(ui, &mut self.anchors, tip_key, "nav_board", item_rect),
                    View::Gantt => nav_anchor(ui, &mut self.anchors, tip_key, "nav_timeline", item_rect),
                    _ => {}
                }
                if nav_item(ui, &mut y, label, *ic, label, self.view == *v, badge, None, &tip) {
                    self.actions.push(Action::SetView(*v));
                }
            }
            let ai_dot = if self.assistant.busy() { Some(t.accent) } else { None };
            // the Assistant runs Claude Code on this computer, which a web page can't do
            if !ON_WEB && nav_item(ui, &mut y, "assistant", Icon::Chat, "Assistant", self.view == View::Assistant, None, ai_dot, "Assistant  (⌘9)") {
                self.actions.push(Action::SetView(View::Assistant));
            }
            y += 10.0;
            if !collapsed {
                caps(&p, pos2(x0 + 6.0, y + 8.0), "TEAM", t.ink3);
                y += 22.0;
            }
            let people = self.proj.resources.len();
            if nav_item(ui, &mut y, "people", Icon::People, "People", self.view == View::Resources, Some(people.to_string()), if over { Some(t.danger) } else { None }, "People  (⌘8)") {
                self.actions.push(Action::SetView(View::Resources));
            }
            if nav_item(ui, &mut y, "workload", Icon::Chart, "Workload", self.view == View::Workload, None, if over { Some(t.danger) } else { None }, "Workload  ·  Who is busy when") {
                self.actions.push(Action::SetView(View::Workload));
            }
            y += 10.0;
            if !collapsed {
                caps(&p, pos2(x0 + 6.0, y + 8.0), "PROJECT", t.ink3);
                y += 22.0;
            }
            if nav_item(ui, &mut y, "pinfo", Icon::Info, "Project details", false, None, None, "Project details") {
                self.actions.push(Action::ProjectInfo);
            }
            let (wt_label, wt_tip) = if simple { ("Days off", "Working days, hours and holidays (Working time)") } else { ("Working time", "Working time and holidays") };
            if nav_item(ui, &mut y, "wtime", Icon::Clock, wt_label, false, None, None, wt_tip) {
                self.actions.push(Action::WorkingTime);
            }
            if !simple && nav_item(ui, &mut y, "base", Icon::Flag, "Save baseline", false, None, None, "Save the current plan as the baseline") {
                self.actions.push(Action::SetBaseline);
            }
            // Simple mode switch
            if !collapsed {
                y += 6.0;
                let r = Rect::from_min_max(pos2(x0, y), pos2(x1, y + 34.0));
                y += 36.0;
                let resp = ui.interact(r, Id::new("simple_switch"), Sense::click());
                if resp.hovered() {
                    p.rect_filled(r, 8.0, t.hover);
                }
                icon(&p, Icon::Sparkle, pos2(r.left() + 18.0, r.center().y), 16.0, if simple { t.accent } else { t.ink2 });
                p.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, "Simple mode", md(13.5), t.ink2);
                let sw = Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), vec2(28.0, 16.0));
                p.rect_filled(sw, 8.0, if simple { t.accent } else { t.line_strong });
                let kx = if simple { sw.right() - 8.0 } else { sw.left() + 8.0 };
                p.circle_filled(pos2(kx, sw.center().y), 6.0, Color32::WHITE);
                let tip = if simple { "On: just the basics, in everyday words. Turn off to see every Microsoft Project tool." } else { "Off: every tool is showing. Turn on for just the basics, in everyday words." };
                if resp.on_hover_text(tip).clicked() {
                    self.actions.push(Action::ToggleSimple);
                }
                nav_anchor(ui, &mut self.anchors, tip_key, "simple_toggle", r);
            }
            ui.advance_cursor_after_rect(Rect::from_min_max(pos2(x0, y0), pos2(x1, y)));
            y - y0
        });
        let y = nav_rect.top() + out.inner;
        // a hairline once scrolled, and a fade where the list goes on below
        let off = out.state.offset.y;
        if off > 0.5 {
            p.line_segment([nav_rect.left_top(), nav_rect.right_top()], Stroke::new(1.0, t.line));
        }
        if off + out.inner_rect.height() < out.content_size.y - 0.5 {
            let h = 28.0f32.min(nav_rect.height());
            let steps = 14;
            for i in 0..steps {
                let a = (i + 1) as f32 / steps as f32;
                let y0 = nav_rect.bottom() - h + h * i as f32 / steps as f32;
                let strip = Rect::from_min_max(pos2(nav_rect.left(), y0), pos2(nav_rect.right(), y0 + h / steps as f32 + 0.5));
                p.rect_filled(strip, 0.0, t.sidebar.gamma_multiply(a * a));
            }
        }

        // footer: progress card and settings
        let st = self.stats();
        if !collapsed {
            let card = Rect::from_min_max(pos2(x0, foot - 104.0), pos2(x1, foot - 8.0));
            if card.top() > y + 8.0 {
                p.rect(card, 10.0, t.surface, Stroke::new(1.0, t.line), StrokeKind::Inside);
                ring(&p, pos2(card.left() + 30.0, card.top() + 32.0), 15.0, 4.5, st.pct, t.accent);
                p.text(pos2(card.left() + 30.0, card.top() + 32.0), Align2::CENTER_CENTER, format!("{}", (st.pct * 100.0).round()), sb(11.0), t.ink);
                let name = trunc(&p, &self.proj.name, sb(13.0), t.ink, card.width() - 70.0);
                put(&p, pos2(card.left() + 56.0, card.top() + 24.0), name, t.ink);
                p.text(pos2(card.left() + 56.0, card.top() + 42.0), Align2::LEFT_CENTER, format!("{}% complete", (st.pct * 100.0).round()), rg(12.0), t.ink2);
                let days = (st.finish.date() - self.today).num_days();
                let (txt, col) = if st.done == st.total && st.total > 0 {
                    ("All tasks done".to_string(), t.success)
                } else if days < 0 {
                    (format!("Finish was {} day{} ago", -days, if days == -1 { "" } else { "s" }), t.danger)
                } else {
                    (format!("{} day{} to finish", days, if days == 1 { "" } else { "s" }), t.ink2)
                };
                p.line_segment([pos2(card.left() + 12.0, card.top() + 62.0), pos2(card.right() - 12.0, card.top() + 62.0)], Stroke::new(1.0, t.line));
                icon(&p, Icon::Flag, pos2(card.left() + 20.0, card.top() + 80.0), 13.0, col);
                p.text(pos2(card.left() + 34.0, card.top() + 80.0), Align2::LEFT_CENTER, txt, rg(12.0), col);
            }
        }
        p.line_segment([pos2(rect.left(), foot), pos2(rect.right() - 1.0, foot)], Stroke::new(1.0, t.line));
        let mode = self.prefs.theme;
        let (theme_icon, theme_tip) = match mode {
            ThemeMode::System => (Icon::Auto, "Theme: match system  (click for light)"),
            ThemeMode::Light => (Icon::Sun, "Theme: light  (click for dark)"),
            ThemeMode::Dark => (Icon::Moon, "Theme: dark  (click to match system)"),
        };
        let mut items: Vec<(&str, Icon, &str)> = vec![
            ("theme", theme_icon, theme_tip),
            ("settings", Icon::Gear, "Settings and display options"),
            ("help", Icon::Help, "Help and keyboard shortcuts"),
        ];
        if collapsed {
            items.truncate(2);
        }
        let n = items.len() as f32;
        let bw = 34.0;
        let total = n * bw + (n - 1.0) * 6.0;
        let mut bx = if collapsed { rect.center().x - bw / 2.0 } else { x0 };
        let mut byy = foot + 11.0;
        if collapsed {
            byy = foot - (n - 1.0) * 40.0 + 11.0;
        }
        let _ = total;
        for (id, ic, tip) in items {
            let r = Rect::from_min_size(pos2(bx, byy), vec2(bw, bw));
            let resp = draw_button(ui, r, Id::new(("foot", id)), Btn::Ghost, Some(ic), "", true, false).on_hover_text(tip);
            if resp.clicked() {
                match id {
                    "theme" => self.actions.push(Action::SetTheme(match mode {
                        ThemeMode::System => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::Dark,
                        ThemeMode::Dark => ThemeMode::System,
                    })),
                    "settings" => {
                        let at = if collapsed { pos2(rect.right() + 6.0, r.bottom()) } else { pos2(r.left(), r.top() - 8.0) };
                        self.toggle_menu(Menu::Settings, at);
                    }
                    _ => self.actions.push(Action::About),
                }
            }
            if collapsed {
                byy += 40.0;
            } else {
                bx += bw + 6.0;
            }
        }
        if !collapsed {
            // command palette hint
            // on a phone there is no keyboard shortcut to show
            let (key, go) = if self.compact { ("Search".to_string(), String::new()) } else { (keys("⌘K"), "Go".to_string()) };
            let key = p.layout_no_wrap(key, md(12.5), t.ink2);
            let go = p.layout_no_wrap(go, rg(12.5), t.ink3);
            let w = 8.0 + key.size().x + 8.0 + go.size().x + 10.0;
            let kr = Rect::from_min_max(pos2(x1 - w, foot + 13.0), pos2(x1, foot + 43.0));
            let resp = ui.interact(kr, Id::new("palette_hint"), Sense::click());
            if resp.hovered() {
                p.rect_filled(kr, 8.0, t.hover);
            }
            let kx = kr.left() + 8.0;
            p.galley(pos2(kx, kr.center().y - key.size().y / 2.0), key.clone(), t.ink2);
            p.galley(pos2(kx + key.size().x + 8.0, kr.center().y - go.size().y / 2.0), go, t.ink3);
            if resp.on_hover_text("Command palette – find any action or task").clicked() {
                self.actions.push(Action::CommandPalette);
            }
        }
    }

    /// On a phone the sidebar slides in over the page from the menu button.
    pub fn drawer(&mut self, ctx: &Context) {
        let t = th();
        let screen = ctx.content_rect();
        let w = SIDEBAR_W.min(screen.width() - 56.0);
        let before = self.actions.len();
        let mut close = false;
        Area::new(Id::new("drawer")).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let (_, scrim) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(if t.dark { 150 } else { 80 }));
            close = scrim.clicked();
            let rect = Rect::from_min_size(screen.min, vec2(w, screen.height()));
            shadow(ui.painter(), rect, 0.0, 24, 0);
            let mut dui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("drawer_sidebar"));
            dui.set_clip_rect(rect);
            // a short drawer (a phone on its side) scrolls its list like the sidebar does
            self.sidebar(&mut dui);
        });
        // going somewhere closes the drawer; switches (theme, simple mode) leave it open
        let went = self.actions[before..].iter().any(|a| !matches!(a, Action::SetTheme(_) | Action::ToggleSimple | Action::ToggleSidebar));
        if close || went || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.drawer_open = false;
        }
    }

    /// The top bar on a phone: menu, title and the few buttons that matter most.
    fn topbar_compact(&mut self, ui: &mut Ui, rect: Rect) {
        let t = th();
        let p = ui.painter().clone();
        let cy = rect.top() + 24.0;
        let mr = Rect::from_center_size(pos2(rect.left() + 8.0 + 18.0, cy), vec2(36.0, 36.0));
        if draw_button(ui, mr, Id::new("drawer_btn"), Btn::Ghost, Some(Icon::Menu), "", true, self.drawer_open).on_hover_text("Views, people and settings").clicked() {
            self.actions.push(Action::ToggleSidebar);
        }
        let mut row = Row { l: rect.left(), r: rect.right() - 8.0, top: cy - 18.0, h: 36.0, font: BTN_FONT };
        if row.right(ui, "more", Btn::Ghost, Some(Icon::Layers), "", true, matches!(self.menu, Some((Menu::Launcher, _)))).on_hover_text("File, export and project menu").clicked() {
            let at = pos2(rect.right() - 8.0 - 230.0, rect.top() + 46.0);
            self.toggle_menu(Menu::Launcher, at);
        }
        let save_kind = if self.dirty { Btn::Primary } else { Btn::Ghost };
        if row.right(ui, "save", save_kind, Some(Icon::Save), "", true, false).on_hover_text("Save").clicked() {
            self.actions.push(Action::Save);
        }
        if row.right(ui, "redo", Btn::Ghost, Some(Icon::Redo), "", !self.redo.is_empty(), false).on_hover_text("Redo").clicked() {
            self.actions.push(Action::Redo);
        }
        if row.right(ui, "undo", Btn::Ghost, Some(Icon::Undo), "", !self.undo.is_empty(), false).on_hover_text("Undo").clicked() {
            self.actions.push(Action::Undo);
        }
        let left = mr.right() + 8.0;
        let limit = row.r - 6.0;
        // title, with a dot while there are unsaved changes
        let dot = if self.dirty { Some(t.warn) } else { None };
        let room = (limit - left - if dot.is_some() { 14.0 } else { 0.0 }).max(20.0);
        let g = trunc(&p, &self.proj.name, display(17.0), t.ink, room);
        let tr = Rect::from_min_size(pos2(left, cy - 9.0 - g.size().y / 2.0), g.size());
        let tresp = ui.interact(tr.expand(4.0), Id::new("title_click"), Sense::click());
        p.galley(tr.min, g, if tresp.hovered() { t.accent_ink } else { t.ink });
        if tresp.on_hover_text("Edit project details").clicked() {
            self.actions.push(Action::ProjectInfo);
        }
        if let Some(c) = dot {
            p.circle_filled(pos2(tr.right() + 9.0, tr.center().y), 3.5, c);
        }
        // dates and size
        let leaves = self.proj.tasks.iter().filter(|t| !t.summary).count();
        let dates = self.date_range_text();
        let meta = format!("{dates}  ·  {} task{}", leaves, if leaves == 1 { "" } else { "s" });
        let fits = p.layout_no_wrap(meta.clone(), rg(12.0), t.ink2).size().x <= limit - left;
        let g = trunc(&p, if fits { &meta } else { &dates }, rg(12.0), t.ink2, limit - left);
        p.galley(pos2(left, cy + 11.0 - g.size().y / 2.0), g, t.ink2);
    }

    // ---- top bar ----

    pub fn topbar(&mut self, ui: &mut Ui, rect: Rect) {
        if self.compact {
            return self.topbar_compact(ui, rect);
        }
        let t = th();
        let p = ui.painter().clone();
        window_drag_area(ui, rect, "topbar");
        let left = rect.left() + PAD + 6.0;
        let ty = rect.top() + 26.0;
        // title
        let max_title = (rect.width() * 0.42).max(160.0);
        let g = trunc(&p, &self.proj.name, display(21.0), t.ink, max_title);
        let tr = Rect::from_min_size(pos2(left, ty - g.size().y / 2.0), g.size());
        let tresp = ui.interact(tr.expand(4.0), Id::new("title_click"), Sense::click());
        p.galley(tr.min, g, if tresp.hovered() { t.accent_ink } else { t.ink });
        if tresp.on_hover_text("Edit project details").clicked() {
            self.actions.push(Action::ProjectInfo);
        }
        // save state
        let (txt, dot, fill, ink) = if self.dirty {
            ("Unsaved", t.warn, t.warn_soft, if t.dark { t.warn } else { mix(t.warn, Color32::BLACK, 0.35) })
        } else if self.path.is_some() {
            ("Saved", t.success, t.success_soft, if t.dark { t.success } else { mix(t.success, Color32::BLACK, 0.25) })
        } else {
            ("Not saved yet", t.ink3, t.chip, t.ink2)
        };
        let g = p.layout_no_wrap(txt.to_string(), md(11.5), ink);
        let pr = Rect::from_min_size(pos2(tr.right() + 12.0, ty - 11.0), vec2(g.size().x + 26.0, 22.0));
        p.rect_filled(pr, 11.0, fill);
        p.circle_filled(pos2(pr.left() + 10.0, ty), 3.0, dot);
        p.galley(pos2(pr.left() + 18.0, ty - g.size().y / 2.0), g, ink);
        let pill_tip = if self.path.is_none() {
            "This plan isn't saved to a file yet. PlanDeck keeps a copy, so closing the window won't lose it. Click Save to keep it as a file."
        } else if self.dirty {
            "Some changes aren't saved to the file yet"
        } else {
            "Everything is saved"
        };
        ui.interact(pr, Id::new("saved_pill"), Sense::hover()).on_hover_text(pill_tip);
        let mut bx = pr.right();
        if let Some(ext) = self.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_uppercase()) {
            bx = pill(&p, pos2(pr.right() + 6.0, ty), &ext, md(10.5), t.chip, t.ink2).right();
        }
        // AutoSave switch, like the one at the top of Microsoft Project's window (not in the
        // browser, where saving downloads a file)
        let title_end = if cfg!(target_arch = "wasm32") {
            bx
        } else {
            let on = self.prefs.autosave && self.path.is_some();
            let g = p.layout_no_wrap("AutoSave".to_string(), md(11.5), t.ink2);
            let sr = Rect::from_min_size(pos2(bx + 12.0, ty - 12.0), vec2(g.size().x + 52.0, 24.0));
            let resp = ui.interact(sr, Id::new("autosave_switch"), Sense::click());
            if resp.hovered() {
                p.rect_filled(sr, 12.0, t.hover);
            }
            p.galley(pos2(sr.left() + 8.0, ty - g.size().y / 2.0), g, t.ink2);
            let sw = Rect::from_center_size(pos2(sr.right() - 22.0, ty), vec2(28.0, 16.0));
            p.rect_filled(sw, 8.0, if on { t.accent } else { t.line_strong });
            let kx = if on { sw.right() - 8.0 } else { sw.left() + 8.0 };
            p.circle_filled(pos2(kx, ty), 6.0, Color32::WHITE);
            let tip = if on {
                format!("Saving automatically {}. Change how often in Settings.", self.prefs.autosave_when())
            } else if self.path.is_none() {
                "Save automatically. You'll pick where to save the project first.".to_string()
            } else {
                format!("Save automatically {}", self.prefs.autosave_when())
            };
            if resp.on_hover_text(tip).clicked() {
                self.actions.push(Action::ToggleAutoSave);
            }
            sr.right()
        };
        // meta line
        let my = rect.top() + 52.0;
        let mut x = left;
        icon(&p, Icon::Calendar, pos2(x + 6.0, my), 13.0, t.ink3);
        x += 18.0;
        let meta = |p: &Painter, x: &mut f32, s: String| {
            let g = p.layout_no_wrap(s, rg(12.5), t.ink2);
            let w = g.size().x;
            p.galley(pos2(*x, my - g.size().y / 2.0), g, t.ink2);
            *x += w;
        };
        meta(&p, &mut x, self.date_range_text());
        let leaves = self.proj.tasks.iter().filter(|t| !t.summary).count();
        if leaves > 0 && self.proj.tasks.iter().any(|t| !t.summary && t.percent < 100) {
            let f = self.proj.finish_date().date();
            p.circle_filled(pos2(x + 8.0, my), 1.5, t.ink3);
            x += 16.0;
            let word = if f < self.today { "should have finished" } else { "finishes" };
            meta(&p, &mut x, format!("{word} {}", crate::easy::relative_days(f, self.today)));
        }
        for s in [format!("{} task{}", leaves, if leaves == 1 { "" } else { "s" }), {
            let n = self.proj.resources.len();
            format!("{} {}", n, if n == 1 { "person" } else { "people" })
        }] {
            p.circle_filled(pos2(x + 8.0, my), 1.5, t.ink3);
            x += 16.0;
            meta(&p, &mut x, s);
        }
        if !self.proj.manager.trim().is_empty() {
            p.circle_filled(pos2(x + 8.0, my), 1.5, t.ink3);
            x += 16.0;
            meta(&p, &mut x, format!("Managed by {}", self.proj.manager.trim()));
        }

        // right side
        let mut row = Row { l: rect.left(), r: rect.right() - PAD - 4.0, top: rect.top() + 20.0, h: 34.0, font: BTN_FONT };
        if row.right(ui, "more", Btn::Ghost, Some(Icon::Layers), "", true, matches!(self.menu, Some((Menu::Launcher, _)))).on_hover_text("File, export and project menu").clicked() {
            let at = pos2(row.r - 230.0, rect.top() + 58.0);
            self.toggle_menu(Menu::Launcher, at);
        }
        let save_kind = if self.dirty { Btn::Primary } else { Btn::Outline };
        if row.right(ui, "save", save_kind, Some(Icon::Save), "Save", true, false).on_hover_text(keys("Save  (⌘S)")).clicked() {
            self.actions.push(Action::Save);
        }
        if row.right(ui, "open", Btn::Ghost, Some(Icon::Folder), "", true, false).on_hover_text(keys("Open a project  (⌘O)")).clicked() {
            self.actions.push(Action::Open);
        }
        row.divider_right(ui);
        if row.right(ui, "redo", Btn::Ghost, Some(Icon::Redo), "", !self.redo.is_empty(), false).on_hover_text(keys("Redo  (⇧⌘Z)")).clicked() {
            self.actions.push(Action::Redo);
        }
        if row.right(ui, "undo", Btn::Ghost, Some(Icon::Undo), "", !self.undo.is_empty(), false).on_hover_text(keys("Undo  (⌘Z)")).clicked() {
            self.actions.push(Action::Undo);
        }
        row.divider_right(ui);

        // search box
        let sw = (row.r - x.max(title_end) - 40.0).clamp(0.0, 320.0);
        if sw > 140.0 {
            let sr = Rect::from_min_max(pos2(row.r - sw, rect.top() + 20.0), pos2(row.r, rect.top() + 54.0));
            self.search_box(ui, sr);
        }
    }

    fn search_box(&mut self, ui: &mut Ui, sr: Rect) {
        let t = th();
        let id = Id::new("search_box");
        let focused = ui.memory(|m| m.has_focus(id));
        let hovered = ui.rect_contains_pointer(sr);
        let p = ui.painter().clone();
        p.rect(
            sr,
            9.0,
            if focused { t.surface } else if hovered { t.hover } else { t.sunken },
            Stroke::new(if focused { 1.5 } else { 1.0 }, if focused { t.accent } else { t.line }),
            StrokeKind::Inside,
        );
        if focused {
            p.rect_stroke(sr.expand(3.0), 11.0, Stroke::new(3.0, mix(t.accent, t.bg, 0.8)), StrokeKind::Inside);
        }
        icon(&p, Icon::Search, pos2(sr.left() + 18.0, sr.center().y), 14.0, if focused { t.accent } else { t.ink3 });
        let right_w = if self.filtering() { 96.0 } else { 40.0 };
        let er = Rect::from_min_max(pos2(sr.left() + 32.0, sr.top() + 2.0), pos2(sr.right() - right_w, sr.bottom() - 2.0));
        let te = TextEdit::singleline(&mut self.filter)
            .id(id)
            .frame(Frame::NONE)
            .font(rg(13.5))
            .hint_text(RichText::new("Search tasks, people, notes or fields").color(t.ink3))
            .margin(vec2(2.0, 0.0))
            .vertical_align(Align::Center)
            .desired_width(er.width());
        let r = ui.put(er, te);
        if self.focus_search {
            r.request_focus();
            self.focus_search = false;
        }
        if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.filter.clear();
            r.surrender_focus();
        }
        if r.changed() {
            self.grid_scroll_y = 0.0;
            self.scroll_y = 0.0;
            self.board_scroll = 0.0;
        }
        if self.filtering() {
            let n = (0..self.proj.tasks.len()).filter(|&i| self.task_matches(i)).count();
            let cr = Rect::from_center_size(pos2(sr.right() - 16.0, sr.center().y), vec2(22.0, 22.0));
            let resp = ui.interact(cr, Id::new("search_clear"), Sense::click());
            p.circle_filled(cr.center(), 9.0, if resp.hovered() { t.line_strong } else { t.chip });
            icon(&p, Icon::Close, cr.center(), 9.0, t.ink2);
            if resp.on_hover_text("Clear the search").clicked() {
                self.filter.clear();
            }
            p.text(pos2(cr.left() - 6.0, sr.center().y), Align2::RIGHT_CENTER, format!("{n} found"), md(11.5), if n == 0 { t.danger } else { t.accent_ink });
        } else if !focused {
            let key = p.layout_no_wrap(keys("⌘F"), md(10.5), t.ink3);
            let w = (key.size().x + 12.0).max(28.0);
            let kr = Rect::from_min_max(pos2(sr.right() - 8.0 - w, sr.center().y - 10.0), pos2(sr.right() - 8.0, sr.center().y + 10.0));
            p.rect(kr, 5.0, t.surface, Stroke::new(1.0, t.line), StrokeKind::Inside);
            p.galley(kr.center() - key.size() / 2.0, key, t.ink3);
        }
    }

    // ---- toolbar ----

    /// Name of the completed-tasks switch: "Completed" while they show, "N hidden" while hidden.
    fn done_toggle_label(&self) -> String {
        if self.prefs.hide_done {
            format!("{} hidden", self.hidden_done_count())
        } else {
            "Completed".to_string()
        }
    }

    /// The completed-tasks switch. Like Insights it is highlighted while the tasks show; while they
    /// are hidden it says how many, so hidden tasks are never a surprise.
    fn done_toggle(&mut self, ui: &mut Ui, row: &mut Row, icon_only: bool) {
        let hidden = self.prefs.hide_done;
        let label = if icon_only { String::new() } else { self.done_toggle_label() };
        let tip = if hidden { "Completed tasks are hidden – click to show them" } else { "Completed tasks are showing – click to hide them" };
        if row.right(ui, "done_toggle", if hidden { Btn::Outline } else { Btn::Ghost }, Some(Icon::Check), &label, true, !hidden).on_hover_text(tip).clicked() {
            self.actions.push(Action::ToggleDoneTasks);
        }
    }

    /// Name of the Board's people filter: who the cards are shown for.
    fn board_people_label(&self) -> String {
        match self.board_people() {
            BoardPeople::Everyone => "Everyone".to_string(),
            BoardPeople::Nobody => "No one assigned".to_string(),
            BoardPeople::Person(u) => {
                let name = self.proj.resources.iter().find(|r| r.uid == u).map(|r| r.name.trim()).unwrap_or("");
                if name.chars().count() > 18 {
                    format!("{}…", name.chars().take(17).collect::<String>())
                } else {
                    name.to_string()
                }
            }
        }
    }

    /// The Board's people filter: a button naming whose cards show, opening a list of people.
    fn board_people_button(&mut self, ui: &mut Ui, row: &mut Row, bar: Rect, icon_only: bool) {
        let on = self.board_people() != BoardPeople::Everyone;
        let label = if icon_only { String::new() } else { self.board_people_label() };
        let open = matches!(self.menu, Some((Menu::BoardPeople, _)));
        let tip = if on { format!("Showing cards for {} – click to choose someone else", self.board_people_label()) } else { "Show only one person's cards".to_string() };
        let resp = row.right(ui, "board_people", if on { Btn::Outline } else { Btn::Ghost }, Some(Icon::People), &label, true, on || open).on_hover_text(tip);
        if resp.clicked() {
            self.toggle_menu(Menu::BoardPeople, pos2(resp.rect.left(), bar.bottom() + 4.0));
        }
    }

    pub fn toolbar(&mut self, ui: &mut Ui, rect: Rect) {
        // a bar drag belongs to the Gantt chart: drop one left over when another view shows
        // (it would hold off auto save, and finish on a later drag)
        if self.drag.is_some() && !matches!(self.view, View::Gantt | View::Tracking) {
            self.drag = None;
        }
        if !self.compact {
            self.toolbar_row(ui, rect);
            return;
        }
        // On a phone the buttons don't all fit: they keep their size and the bar scrolls
        // sideways. It is laid out as wide as it needed last frame.
        let need = self.toolbar_need.max(rect.width());
        let mut bar = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("toolbar_bar"));
        bar.set_clip_rect(rect.intersect(ui.clip_rect()));
        let out = ScrollArea::horizontal().id_salt("toolbar_scroll").auto_shrink([false, false]).scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut bar, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(need, rect.height()), Sense::hover());
            self.toolbar_row(ui, r)
        });
        self.toolbar_need = need - out.inner;
        // fade the edge that has more buttons behind it
        let t = th();
        let off = out.state.offset.x;
        let p = ui.painter();
        let fade = |x0: f32, x1: f32, from_left: bool| {
            let n = 12;
            for k in 0..n {
                let a = k as f32 / n as f32;
                let xa = x0 + (x1 - x0) * a;
                let xb = x0 + (x1 - x0) * (a + 1.0 / n as f32);
                let alpha = if from_left { 1.0 - a } else { a };
                p.rect_filled(Rect::from_min_max(pos2(xa.min(xb), rect.top()), pos2(xa.max(xb), rect.bottom())), 0.0, t.bg.gamma_multiply(alpha));
            }
        };
        if off > 1.0 {
            fade(rect.left(), rect.left() + 28.0, true);
        }
        if off + rect.width() < need - 1.0 {
            fade(rect.right() - 28.0, rect.right(), false);
        }
        if self.toolbar_need > rect.width() + 0.5 && (self.toolbar_need - need).abs() > 0.5 {
            ui.ctx().request_repaint();
        }
    }

    /// The toolbar's buttons laid out in `rect`. Returns the room left over between the
    /// tools on the left and those on the right (negative when they overlap).
    fn toolbar_row(&mut self, ui: &mut Ui, rect: Rect) -> f32 {
        let t = th();
        let p = ui.painter().clone();
        let phone = self.compact;
        let mut compact = phone || rect.width() < 1380.0;
        let very_compact = !phone && rect.width() < 900.0;
        let (title, ic) = view_title(self.view);
        let mut row = Row { l: rect.left() + PAD + 6.0, r: rect.right() - PAD - 4.0, top: rect.top() + 6.0, h: 40.0, font: TOOLBAR_FONT };
        // view name
        icon(&p, ic, pos2(row.l + 9.0, rect.center().y), 17.0, t.accent);
        let g = p.layout_no_wrap(title.to_string(), sb(15.0), t.ink);
        let gw = g.size().x;
        p.galley(pos2(row.l + 26.0, rect.center().y - g.size().y / 2.0), g, t.ink);
        row.l += 26.0 + gw + 8.0;
        row.divider_left(ui);
        let has_sel = !self.sel.is_empty();
        let task_view = matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet | View::Board);
        let all_done = has_sel && self.sel.iter().all(|&i| self.proj.tasks.get(i).map(|t| t.percent >= 100).unwrap_or(false));
        let done_label = match (all_done, self.simple()) {
            (true, _) => "Reopen",
            (false, true) => "Done!",
            (false, false) => "Complete",
        };
        // width the task tools on the left need with their names showing
        let bw = |ic: Option<Icon>, l: &str| row.width(&p, ic, l) + 4.0;
        let left_full = if task_view {
            let mut w = bw(Some(Icon::Plus), "Task") + bw(Some(Icon::Milestone), "Milestone") + 22.0;
            if self.view != View::Board && !self.simple() {
                w += bw(Some(Icon::Layers), "Summary") + 22.0 + 4.0 * bw(Some(Icon::Link), "");
            }
            w + bw(Some(Icon::Check), done_label) + bw(Some(Icon::Info), "Details") + bw(Some(Icon::Trash), "")
        } else {
            0.0
        };
        // In the table views the right-hand tools are only a few toggles: name them whenever
        // they and the task tools on the left all fit with their names.
        if matches!(self.view, View::Grid | View::TaskSheet | View::Board) {
            let mut right_full = 0.0;
            if self.view != View::TaskSheet {
                right_full += bw(Some(Icon::Sparkle), "Insights");
            }
            if self.view == View::Board {
                right_full += bw(Some(Icon::People), &self.board_people_label());
            }
            if self.view != View::Board {
                right_full += bw(Some(Icon::ChevronDown), "Expand") + bw(Some(Icon::ChevronRight), "Collapse") + bw(Some(Icon::Check), &self.done_toggle_label());
            }
            if self.view == View::Grid {
                right_full += bw(Some(Icon::Bookmark), "Views")
                    + bw(Some(Icon::GroupBy), "Group")
                    + bw(Some(Icon::Sort), "Sort")
                    + bw(Some(Icon::Filter), "Filter")
                    + 22.0;
            } else if self.view == View::TaskSheet {
                right_full += bw(Some(Icon::Filter), "Filter") + 22.0;
            }
            compact = phone || row.r - row.l - 8.0 - right_full < left_full;
        } else if matches!(self.view, View::Gantt | View::Tracking) {
            let mut right_full = bw(Some(Icon::Fit), "All") + bw(None, "Months") + bw(None, "Weeks") + bw(None, "Days") + bw(None, "Today") + bw(Some(Icon::Filter), "Filter") + 44.0;
            if !self.simple() {
                right_full += bw(Some(Icon::Sparkle), "Overview") + bw(Some(Icon::Flag), "Baseline") + bw(Some(Icon::Target), "Critical");
            }
            if self.prefs.hide_done {
                right_full += bw(Some(Icon::Check), &self.done_toggle_label()) + 22.0;
            }
            compact = compact || row.r - row.l - 8.0 - right_full < left_full;
        }
        let lbl = |s: &'static str| if compact { "" } else { s };

        // In Gantt, Tracking and Calendar the "Hide done" switch lives in the View menu; while it is
        // on, say so on the right so hidden tasks are never a surprise. Clicking shows them again.
        if self.prefs.hide_done && matches!(self.view, View::Gantt | View::Tracking | View::Calendar) {
            self.done_toggle(ui, &mut row, very_compact);
            row.divider_right(ui);
        }
        // view-specific tools on the right
        match self.view {
            View::Gantt | View::Tracking => {
                let filter = row.right(ui, "timeline_filter", Btn::Ghost, Some(Icon::Filter), lbl("Filter"), true, self.grid_filter_active()).on_hover_text("Show only tasks that match a status, due date, person or flag");
                if filter.clicked() {
                    self.toggle_menu(Menu::Filter, pos2(filter.rect.left(), filter.rect.bottom() + 6.0));
                }
                row.divider_right(ui);
                // zoom: named steps instead of magnifying glasses (⌘+ / ⌘− still work)
                let zooms: [(&str, &str, Option<usize>, &str); 4] = [
                    ("z_all", "All", None, "Fit the whole project in the window"),
                    ("z_months", "Months", Some(1), "See months at a glance  (⌘−)"),
                    ("z_weeks", "Weeks", Some(3), "See week by week"),
                    ("z_days", "Days", Some(6), "See every day  (⌘+)"),
                ];
                for (id, label, z, tip) in zooms {
                    let active = match z {
                        Some(1) => self.zoom <= 1,
                        Some(3) => (2..=4).contains(&self.zoom),
                        Some(_) => self.zoom >= 5,
                        None => false,
                    };
                    if row.right(ui, id, Btn::Ghost, if z.is_none() { Some(Icon::Fit) } else { None }, label, true, active).on_hover_text(keys(tip)).clicked() {
                        self.actions.push(z.map(Action::SetZoom).unwrap_or(Action::ZoomEntire));
                    }
                }
                if row.right(ui, "today", Btn::Outline, None, "Today", true, false).on_hover_text("Scroll to today").clicked() {
                    self.actions.push(Action::GoToToday);
                }
                row.divider_right(ui);
                let tl = self.show_timeline;
                if !self.simple() && !very_compact && row.right(ui, "strip", Btn::Ghost, Some(Icon::Sparkle), lbl("Overview"), true, tl).on_hover_text("Show the project overview strip above the chart").clicked() {
                    self.actions.push(Action::ToggleTimelineStrip);
                }
                let base_on = self.show_baseline || self.view == View::Tracking;
                if !self.simple() && row.right(ui, "baseline", Btn::Ghost, Some(Icon::Flag), lbl("Baseline"), self.view != View::Tracking, base_on).on_hover_text("Show baseline bars under the tasks").clicked() {
                    self.actions.push(Action::ToggleBaseline);
                }
                let crit_on = self.show_critical || self.view == View::Tracking;
                if !self.simple() && row.right(ui, "crit", Btn::Ghost, Some(Icon::Target), lbl("Critical"), self.view != View::Tracking, crit_on).on_hover_text("Highlight the tasks that decide the finish date").clicked() {
                    self.actions.push(Action::ToggleCritical);
                }
            }
            View::Calendar => {
                let month = chrono::NaiveDate::from_ymd_opt(self.cal_month.year(), self.cal_month.month(), 1).unwrap();
                if row.right(ui, "cal_next", Btn::Ghost, Some(Icon::ChevronRight), "", true, false).on_hover_text("Next month").clicked() {
                    self.cal_month = month + chrono::Duration::days(32);
                }
                row.text_right(ui, &month.format("%B %Y").to_string(), sb(14.0), t.ink, 130.0);
                if row.right(ui, "cal_prev", Btn::Ghost, Some(Icon::ChevronLeft), "", true, false).on_hover_text("Previous month").clicked() {
                    self.cal_month = month - chrono::Duration::days(1);
                }
                if row.right(ui, "cal_today", Btn::Outline, None, "Today", true, false).clicked() {
                    self.cal_month = self.today;
                }
                if row.right(ui, "cal_start", Btn::Ghost, Some(Icon::Flag), lbl("Start"), true, false).on_hover_text("Go to the month the project starts").clicked() {
                    self.cal_month = self.proj.start_moment().date();
                }
                let crit = self.show_critical;
                if !self.simple() && row.right(ui, "cal_crit", Btn::Ghost, Some(Icon::Target), lbl("Critical"), true, crit).clicked() {
                    self.actions.push(Action::ToggleCritical);
                }
            }
            View::Network => {
                if row.right(ui, "net_reset", Btn::Outline, Some(Icon::Fit), "Reset", true, false).clicked() {
                    self.net_offset = vec2(24.0, 24.0);
                }
                if !compact {
                    row.divider_right(ui);
                    let legend = [(t.danger, "Critical"), (t.accent, "Scheduled"), (t.success, "Done")];
                    for (c, l) in legend.iter().rev() {
                        let g = p.layout_no_wrap(l.to_string(), rg(12.5), t.ink2);
                        let w = g.size().x + 18.0;
                        let x = row.r - w;
                        p.circle_filled(pos2(x + 5.0, rect.center().y), 4.0, *c);
                        p.galley(pos2(x + 14.0, rect.center().y - g.size().y / 2.0), g, t.ink2);
                        row.r -= w + 12.0;
                    }
                }
            }
            View::Resources => {
                if row.right(ui, "res_del", Btn::Ghost, Some(Icon::Trash), lbl("Remove"), self.res_sel.is_some(), false).on_hover_text("Remove the selected person").clicked() {
                    self.actions.push(Action::DeleteResource);
                }
                if row.right(ui, "res_add", Btn::Soft, Some(Icon::Plus), "Person", true, false).on_hover_text("Add a person or resource").clicked() {
                    self.actions.push(Action::AddResource);
                }
            }
            View::Workload => {
                if row.right(ui, "workload_today", Btn::Ghost, Some(Icon::Today), if very_compact { "" } else { "Today" }, true, false).on_hover_text("Scroll to this week").clicked() {
                    self.work_scroll_x = self.work_today_scroll;
                }
                if !very_compact {
                    row.divider_right(ui);
                    let legend = [(t.success, "Planned"), (t.warn, "Full"), (t.danger, "Overbooked")];
                    for (c, l) in legend.iter().rev() {
                        let g = p.layout_no_wrap(l.to_string(), rg(12.5), t.ink2);
                        let w = g.size().x + 18.0;
                        let x = row.r - w;
                        p.circle_filled(pos2(x + 5.0, rect.center().y), 4.0, *c);
                        p.galley(pos2(x + 14.0, rect.center().y - g.size().y / 2.0), g, t.ink2);
                        row.r -= w + 12.0;
                    }
                }
            }
            View::Grid | View::TaskSheet => {
                self.done_toggle(ui, &mut row, compact && !self.prefs.hide_done || very_compact);
                if !very_compact {
                    let grouped = self.view == View::Grid && self.prefs.grid_group != GridGroup::None;
                    if row.right(ui, "collapse_all", Btn::Ghost, Some(Icon::ChevronRight), lbl("Collapse"), true, false).on_hover_text(if grouped { "Fold every group" } else { "Collapse all summary tasks" }).clicked() {
                        self.actions.push(Action::CollapseAll);
                    }
                    if row.right(ui, "expand_all", Btn::Ghost, Some(Icon::ChevronDown), lbl("Expand"), true, false).on_hover_text(if grouped { "Open every group" } else { "Expand all summary tasks" }).clicked() {
                        self.actions.push(Action::ExpandAll);
                    }
                }
                if self.view == View::Grid {
                    row.divider_right(ui);
                    let views = row.right(ui, "grid_views", Btn::Ghost, Some(Icon::Bookmark), lbl("Views"), true, matches!(self.menu, Some((Menu::Views, _)))).on_hover_text("Saved views: filters, sort and grouping");
                    if views.clicked() {
                        self.toggle_menu(Menu::Views, pos2(views.rect.left(), views.rect.bottom() + 6.0));
                    }
                    let group = row.right(ui, "grid_group", Btn::Ghost, Some(Icon::GroupBy), lbl("Group"), true, self.prefs.grid_group != GridGroup::None).on_hover_text("Group the task list by phase, person or status");
                    if group.clicked() {
                        self.toggle_menu(Menu::Group, pos2(group.rect.left(), group.rect.bottom() + 6.0));
                    }
                    let sort = row.right(ui, "grid_sort", Btn::Ghost, Some(Icon::Sort), lbl("Sort"), true, !self.grid_sort_specs().is_empty()).on_hover_text("Sort by a column, or add another column to the sort");
                    if sort.clicked() {
                        self.toggle_menu(Menu::Sort, pos2(sort.rect.left(), sort.rect.bottom() + 6.0));
                    }
                    let filter = row.right(ui, "grid_filter", Btn::Ghost, Some(Icon::Filter), lbl("Filter"), true, self.grid_filter_active()).on_hover_text("Show only tasks that match a status, due date, person or flag");
                    if filter.clicked() {
                        self.toggle_menu(Menu::Filter, pos2(filter.rect.left(), filter.rect.bottom() + 6.0));
                    }
                } else if self.view == View::TaskSheet {
                    row.divider_right(ui);
                    let filter = row.right(ui, "sheet_filter", Btn::Ghost, Some(Icon::Filter), lbl("Filter"), true, self.grid_filter_active()).on_hover_text("Show only tasks that match a status, due date, person or flag");
                    if filter.clicked() {
                        self.toggle_menu(Menu::Filter, pos2(filter.rect.left(), filter.rect.bottom() + 6.0));
                    }
                }
            }
            View::Board => self.board_people_button(ui, &mut row, rect, very_compact || compact && self.board_people() == BoardPeople::Everyone),
            View::Assistant => {
                let has = !self.assistant.msgs.is_empty() || self.assistant.busy();
                if row.right(ui, "ai_new", Btn::Ghost, Some(Icon::Plus), lbl("New chat"), has, false).on_hover_text("Start a new conversation").clicked() {
                    self.assistant_new_chat();
                }
            }
        }
        if self.view == View::Grid || self.view == View::Board {
            let on = !self.prefs.hide_summary;
            if !very_compact && row.right(ui, "cards", Btn::Ghost, Some(Icon::Sparkle), lbl("Insights"), true, on).on_hover_text("Show or hide the project summary cards").clicked() {
                self.actions.push(Action::ToggleSummaryCards);
            }
        }
        // task tools on the left, named whenever the remaining space allows
        let avail = row.r - row.l - 8.0;
        let compact = phone || avail < left_full;
        let very_compact = !phone && avail < 480.0;
        let lbl = |s: &'static str| if compact { "" } else { s };
        if task_view {
            if row.left(ui, "add", Btn::Soft, Some(Icon::Plus), if very_compact { "" } else { "Task" }, true, false).on_hover_text(keys("Insert a task  (⌘I)")).clicked() {
                self.actions.push(Action::InsertTask);
            }
            if row.left(ui, "ms", Btn::Ghost, Some(Icon::Milestone), lbl("Milestone"), true, false).on_hover_text("Insert a milestone").clicked() {
                self.actions.push(Action::InsertMilestone);
            }
            if self.view != View::Board && !self.simple() {
                if row.left(ui, "sum", Btn::Ghost, Some(Icon::Layers), lbl("Summary"), true, false).on_hover_text("Put the selected tasks under a new summary task").clicked() {
                    self.actions.push(Action::InsertSummary);
                }
                row.divider_left(ui);
                if row.left(ui, "outdent", Btn::Ghost, Some(Icon::Outdent), "", has_sel, false).on_hover_text(keys("Outdent  (⇧Tab)")).clicked() {
                    self.actions.push(Action::Outdent);
                }
                if row.left(ui, "indent", Btn::Ghost, Some(Icon::Indent), "", has_sel, false).on_hover_text("Indent – make a subtask  (Tab)").clicked() {
                    self.actions.push(Action::Indent);
                }
                if row.left(ui, "link", Btn::Ghost, Some(Icon::Link), "", self.sel.len() > 1, false).on_hover_text(keys("Link the selected tasks, finish to start  (⌘L)")).clicked() {
                    self.actions.push(Action::Link);
                }
                if row.left(ui, "unlink", Btn::Ghost, Some(Icon::Unlink), "", has_sel, false).on_hover_text("Remove links of the selected tasks").clicked() {
                    self.actions.push(Action::Unlink);
                }
            }
            row.divider_left(ui);
            if row.left(ui, "done", Btn::Ghost, Some(Icon::Check), lbl(done_label), has_sel, all_done).on_hover_text("Mark the selected tasks complete").clicked() {
                self.actions.push(Action::Percent(if all_done { 0 } else { 100 }));
            }
            if row.left(ui, "details", Btn::Ghost, Some(Icon::Info), lbl("Details"), self.primary().is_some(), false).on_hover_text(keys("Task details  (⇧F2 or double-click)")).clicked() {
                self.actions.push(Action::TaskInfo);
            }
            if row.left(ui, "dup", Btn::Ghost, Some(Icon::Copy), "", has_sel, false).on_hover_text(keys("Duplicate the selected tasks  (⌘D)")).clicked() {
                self.actions.push(Action::Duplicate);
            }
            if row.left(ui, "del", Btn::Ghost, Some(Icon::Trash), "", has_sel, false).on_hover_text("Delete the selected tasks  (Delete)").clicked() {
                self.actions.push(Action::Delete);
            }
        }
        row.r - row.l
    }

    // ---- summary cards ----

    /// How many problems `issues` finds, worked out again only when something it reads has
    /// changed (the cards are drawn every frame; on a big plan the check is slow).
    fn issue_count(&self, ctx: &Context) -> usize {
        use std::hash::{Hash, Hasher};
        let p = &self.proj;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.today, p.cycle_warning, p.tasks.len(), p.resources.len()).hash(&mut h);
        for t in &p.tasks {
            (t.summary, t.start, t.finish, t.deadline, t.percent, t.duration, t.assignments.len()).hash(&mut h);
            for a in &t.assignments {
                (a.res, a.units.to_bits()).hash(&mut h);
            }
        }
        for r in &p.resources {
            (r.uid, r.overallocated, r.kind, r.max_units.to_bits()).hash(&mut h);
        }
        let key = h.finish();
        let id = Id::new("issue_count_cache");
        if let Some((k, n)) = ctx.data(|d| d.get_temp::<(u64, usize)>(id)) {
            if k == key {
                return n;
            }
        }
        let n = self.issues().len();
        ctx.data_mut(|d| d.insert_temp(id, (key, n)));
        n
    }

    pub fn summary_cards(&mut self, ui: &mut Ui, rect: Rect) {
        let t = th();
        let p = ui.painter().clone();
        let s = self.stats();
        let simple = self.simple();
        let issue_count = self.issue_count(ui.ctx());
        let n = if simple { 3 } else { 5 };
        let gap = 12.0;
        let w = (rect.width() - gap * (n as f32 - 1.0)) / n as f32;
        let card = |k: usize| Rect::from_min_size(pos2(rect.left() + k as f32 * (w + gap), rect.top()), vec2(w, rect.height()));
        let frame = |r: Rect| {
            p.rect(r, CARD_R, t.surface, Stroke::new(1.0, t.line), StrokeKind::Inside);
        };
        let label = |r: Rect, ic: Icon, text: &str, col: Color32| {
            icon(&p, ic, pos2(r.left() + 24.0, r.top() + 24.0), 14.0, col);
            p.text(pos2(r.left() + 38.0, r.top() + 24.0), Align2::LEFT_CENTER, text, md(12.5), t.ink2);
        };
        let big = |r: Rect, text: &str, col: Color32| -> f32 {
            let g = p.layout_no_wrap(text.to_string(), display(25.0), col);
            let gw = g.size().x;
            p.galley(pos2(r.left() + 16.0, r.top() + 42.0), g, col);
            gw
        };
        let sub = |r: Rect, x: f32, text: &str, col: Color32| {
            let g = trunc(&p, text, rg(12.0), col, r.right() - x - 12.0);
            p.galley(pos2(x, r.top() + 55.0 - g.size().y / 2.0 + 0.0), g, col);
        };

        // 1. progress
        let r = card(0);
        frame(r);
        label(r, Icon::Target, "Progress", t.accent);
        let pct = (s.pct * 100.0).round();
        let bw = big(r, &format!("{pct}%"), t.ink);
        sub(r, r.left() + 22.0 + bw, &format!("{} of {} done", s.done, s.total), t.ink2);
        let bar = Rect::from_min_size(pos2(r.left() + 16.0, r.bottom() - 18.0), vec2(w - 32.0, 6.0));
        p.rect_filled(bar, 3.0, t.chip);
        if s.pct > 0.0 {
            p.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * s.pct).max(6.0), 6.0)), 3.0, t.accent);
        }

        // 2. schedule
        let r = card(1);
        frame(r);
        label(r, Icon::Calendar, "Finish date", t.phases[4]);
        let bw = big(r, &s.finish.format("%b %-d").to_string(), t.ink);
        let days = (s.finish.date() - self.today).num_days();
        let (txt, col) = if s.total > 0 && s.done == s.total {
            ("finished".to_string(), t.success)
        } else if days < 0 {
            (format!("{} days late", -days), t.danger)
        } else {
            (format!("in {} day{}", days, if days == 1 { "" } else { "s" }), t.ink2)
        };
        sub(r, r.left() + 22.0 + bw, &txt, col);
        // span bar: elapsed share of the schedule
        let span = (s.finish - s.start).num_minutes().max(1) as f32;
        let el = ((self.today.and_hms_opt(12, 0, 0).unwrap() - s.start).num_minutes() as f32 / span).clamp(0.0, 1.0);
        let bar = Rect::from_min_size(pos2(r.left() + 16.0, r.bottom() - 18.0), vec2(w - 32.0, 6.0));
        p.rect_filled(bar, 3.0, t.chip);
        p.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * el).max(6.0), 6.0)), 3.0, t.phases[4]);
        p.circle_filled(pos2(bar.left() + bar.width() * el, bar.center().y), 5.0, t.surface);
        p.circle_stroke(pos2(bar.left() + bar.width() * el, bar.center().y), 4.0, Stroke::new(2.0, t.phases[4]));

        // 3. attention: problems in plain words, with fixes (click the card)
        let r = card(2);
        let aresp = ui.interact(r, Id::new("attention_card"), Sense::click());
        frame(r);
        if aresp.hovered() {
            p.rect_stroke(r, CARD_R, Stroke::new(1.5, t.accent), StrokeKind::Inside);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let attention = issue_count > 0;
        label(r, Icon::Alert, "Needs attention", if attention { t.danger } else { t.success });
        let bw = big(r, &issue_count.to_string(), if attention { t.danger } else { t.ink });
        sub(r, r.left() + 22.0 + bw, if attention { "to look at – click to see" } else { "all good" }, t.ink2);
        let chip_y = r.bottom() - 18.0;
        let soon_txt = format!("{} due this week", s.due_soon);
        pill(&p, pos2(r.left() + 14.0, chip_y), &soon_txt, md(11.0), t.warn_soft, if t.dark { t.warn } else { mix(t.warn, Color32::BLACK, 0.4) });
        if aresp.on_hover_text("See what needs attention and fix it in one click").clicked() {
            self.toggle_menu(Menu::Attention, pos2(r.left(), r.bottom() + 6.0));
        }
        if simple {
            return;
        }

        // 4. critical path
        let r = card(3);
        frame(r);
        label(r, Icon::Network, "Critical path", t.phases[3]);
        let bw = big(r, &s.critical.to_string(), t.ink);
        sub(r, r.left() + 22.0 + bw, if s.critical == 1 { "open task" } else { "open tasks" }, t.ink2);
        let txt = if s.over_people.is_empty() {
            "Nobody is overbooked".to_string()
        } else {
            format!("{} overbooked", s.over_people.join(", "))
        };
        let (fill, ink) = if s.over_people.is_empty() { (t.success_soft, if t.dark { t.success } else { mix(t.success, Color32::BLACK, 0.3) }) } else { (t.danger_soft, t.danger) };
        let g = trunc(&p, &txt, md(11.0), ink, w - 50.0);
        let pr = Rect::from_min_size(pos2(r.left() + 14.0, r.bottom() - 29.0), vec2(g.size().x + 16.0, 22.0));
        p.rect_filled(pr, 11.0, fill);
        p.galley(pos2(pr.left() + 8.0, pr.center().y - g.size().y / 2.0), g, ink);

        // 5. budget
        let r = card(4);
        frame(r);
        label(r, Icon::Coins, "Budget", t.phases[6]);
        let cost = money(s.cost, &self.proj.currency);
        let cost = cost.trim_end_matches(".00").to_string();
        let bw = big(r, &cost, t.ink);
        let _ = bw;
        let hrs = format!("{} hours of work", fmt_num(s.work.round()));
        // people avatars
        let mut ax = r.left() + 26.0;
        let ay = r.bottom() - 18.0;
        for res in self.proj.resources.iter().take(5) {
            avatar(&p, pos2(ax, ay), 10.0, &res.name);
            ax += 17.0;
        }
        if self.proj.resources.len() > 5 {
            p.circle_filled(pos2(ax, ay), 11.5, t.surface);
            p.circle_filled(pos2(ax, ay), 10.0, t.chip);
            p.text(pos2(ax, ay), Align2::CENTER_CENTER, format!("+{}", self.proj.resources.len() - 5), sb(9.0), t.ink2);
            ax += 17.0;
        }
        let g = trunc(&p, &hrs, rg(12.0), t.ink2, r.right() - ax - 16.0);
        p.galley(pos2(ax + 2.0, ay - g.size().y / 2.0), g, t.ink2);
    }

    // ---- menus ----

    pub fn toggle_menu(&mut self, m: Menu, at: Pos2) {
        if matches!(self.menu, Some((cur, _)) if cur == m) {
            self.menu = None;
        } else {
            self.menu = Some((m, at));
        }
    }

    pub fn show_menu(&mut self, ctx: &Context) {
        let Some((m, at)) = self.menu else { return };
        let t = th();
        let mut acts: Vec<Action> = vec![];
        let mut close = false;
        let (mut crit, mut base, mut wbs, mut tl, mut cards) = (self.show_critical, self.show_baseline, self.show_wbs, self.show_timeline, !self.prefs.hide_summary);
        let mut done_on = !self.prefs.hide_done;
        let simple = self.simple();
        let mut simple_on = simple;
        let scale = self.prefs.ui_scale;
        let mut scale_pick: Option<f32> = None;
        // things that need attention: (text, [(button, action)])
        let issue_list: Vec<(String, Vec<(String, Action)>)> = if m == Menu::Attention {
            let short = |i: usize| crate::easy::short_name(&self.proj.tasks[i].name);
            self.issues()
                .iter()
                .take(10)
                .map(|is| {
                    use crate::easy::Issue;
                    let fixes = match is {
                        Issue::Overdue(i) => vec![("Show".to_string(), Action::RevealTask(*i)), ("Mark done".to_string(), Action::MarkDone(*i))],
                        Issue::Deadline(i) => vec![("Show".to_string(), Action::RevealTask(*i)), ("Open details".to_string(), Action::RevealTaskInfo(*i))],
                        Issue::Overbooked { a, b, .. } => vec![
                            (format!("Do \"{}\" after \"{}\"", short(*b), short(*a)), Action::LinkPair(self.proj.tasks[*a].uid, self.proj.tasks[*b].uid)),
                            ("Show".to_string(), Action::RevealTask(*b)),
                        ],
                        Issue::Loop => vec![("Show the links".to_string(), Action::SetView(View::Gantt))],
                    };
                    (self.issue_text(is), fixes)
                })
                .collect()
        } else {
            vec![]
        };
        // Board people filter: (choice, name, cards) for everyone with a card, then "No one assigned"
        let board_pick = self.board_people();
        let board_people: Vec<(BoardPeople, String, usize)> = if m == Menu::BoardPeople {
            let filtering = self.filtering();
            let cards: Vec<usize> = (0..self.proj.tasks.len()).filter(|&i| !self.proj.tasks[i].summary && (!filtering || self.task_matches(i))).collect();
            let mut out: Vec<(BoardPeople, String, usize)> = self
                .proj
                .resources
                .iter()
                .map(|r| (BoardPeople::Person(r.uid), r.name.clone(), cards.iter().filter(|&&i| self.proj.tasks[i].assignments.iter().any(|a| a.res == r.uid)).count()))
                .collect();
            out.push((BoardPeople::Nobody, "No one assigned".to_string(), cards.iter().filter(|&&i| self.proj.tasks[i].assignments.is_empty()).count()));
            out.insert(0, (BoardPeople::Everyone, "Everyone".to_string(), cards.len()));
            out
        } else {
            vec![]
        };
        let mut board_choice: Option<BoardPeople> = None;
        let theme_mode = self.prefs.theme;
        let autosave = if self.prefs.autosave { self.prefs.autosave_every() } else { 0 };
        let mut auto_update = !self.prefs.manual_updates;
        let can_undo = !self.undo.is_empty();
        let can_redo = !self.redo.is_empty();
        let has_sel = !self.sel.is_empty();
        // Copy, cut, paste and duplicate apply to the task selection, which the other views don't show.
        let task_sel = has_sel && matches!(self.view, View::Grid | View::Board | View::Gantt | View::Tracking | View::TaskSheet);
        let can_paste = task_sel && self.task_clip.as_ref().is_some_and(|c| !c.is_empty());
        // columns of the Grid: (column, title, shown)
        let col_list: Vec<(crate::grid::GCol, String, bool)> =
            self.grid_movable_order().into_iter().map(|c| (c, self.gcol_title(c), !self.grid_col_hidden(c))).collect();
        let visible_cols: Vec<crate::grid::GCol> = col_list.iter().filter(|x| x.2).map(|x| x.0).collect();
        let mut col_toggles: Vec<(crate::grid::GCol, bool)> = vec![];
        let recent: Vec<std::path::PathBuf> = self.recent_files().into_iter().filter(|p| Some(p) != self.path.as_ref()).take(5).collect();
        let mut theme_pick: Option<ThemeMode> = None;
        let mut autosave_pick: Option<u32> = None;
        let mut autosave_toggle = false;
        let mut delete = false;
        let mut view_apply: Option<usize> = None;
        let mut view_delete: Option<usize> = None;
        // Grid view state lives here while the menu is open; it is written back after it closes.
        let mut grid_filter = self.grid_filter.clone();
        let mut grid_group = self.prefs.grid_group;
        let grid_sort = self.prefs.grid_sort.clone();
        let grid_group_before = grid_group;
        let column_sort = match m {
            Menu::Column(c) => self.grid_sort_pos(c),
            _ => None,
        };
        let sort_rows: Vec<(String, crate::grid::GCol)> = self
            .grid_sort_specs()
            .iter()
            .map(|(c, desc)| (format!("{} {}", self.gcol_title(*c), if *desc { "↓" } else { "↑" }), *c))
            .collect();
        let sort_any = !self.prefs.grid_sort.is_empty();
        // people and counts for the filter menu
        let (filter_total, filter_nobody, filter_people): (usize, usize, Vec<(String, String, usize)>) = if m == Menu::Filter {
            let base: Vec<usize> = (0..self.proj.tasks.len())
                .filter(|&i| !self.proj.tasks[i].summary && self.task_matches(i) && !self.done_hidden(i))
                .collect();
            let people = self
                .proj
                .resources
                .iter()
                .map(|r| {
                    let n = base.iter().filter(|&&i| self.proj.tasks[i].assignments.iter().any(|a| a.res == r.uid)).count();
                    (r.name.clone(), r.name.clone(), n)
                })
                .collect();
            let nobody = base.iter().filter(|&&i| self.proj.tasks[i].assignments.is_empty()).count();
            (base.len(), nobody, people)
        } else {
            (0, 0, vec![])
        };
        let saved_views: Vec<String> = if m == Menu::Views { self.prefs.saved_views.iter().map(|v| v.name.clone()).collect() } else { vec![] };
        let screen = ctx.content_rect();
        let from_below = at.y > screen.center().y;
        let max_h = if from_below { at.y - screen.top() - 16.0 } else { screen.bottom() - at.y - 16.0 };
        // Menus can change height (a view is saved, a list is filtered); a fresh scroll area for
        // each shape stops the previous opening's height being reused.
        let menu_salt = match m {
            Menu::Views => format!("views:{}", saved_views.len()),
            _ => format!("{m:?}"),
        };
        let area = Area::new(Id::new("chrome_menu"))
            .order(Order::Foreground)
            .fixed_pos(at)
            .pivot(if from_below { Align2::LEFT_BOTTOM } else { Align2::LEFT_TOP })
            .constrain(true)
            .show(ctx, |ui| {
            Frame::NONE
                .fill(t.raised)
                .stroke(Stroke::new(1.0, t.line))
                .corner_radius(12.0)
                .shadow(epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(if t.dark { 150 } else { 34 }) })
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(258.0);
                    ScrollArea::vertical().id_salt(menu_salt).max_height(max_h.max(200.0) - 12.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.set_width(258.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut item = |ui: &mut Ui, ic: Option<Icon>, label: &str, key: &str, enabled: bool, act: Action| {
                        if menu_item(ui, ic, label, &keys(key), enabled, false) {
                            acts.push(act);
                            close = true;
                        }
                    };
                    match m {
                        Menu::Launcher => {
                            heading(ui, "File");
                            item(ui, Some(Icon::File), "New project", "⌘N", true, Action::New);
                            item(ui, Some(Icon::Folder), "Open…", "⌘O", true, Action::Open);
                            for path in &recent {
                                let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                                item(ui, None, &name, "", true, Action::OpenPath(path.clone()));
                            }
                            item(ui, Some(Icon::Save), "Save", "⌘S", true, Action::Save);
                            item(ui, None, "Save as…", "⇧⌘S", true, Action::SaveAs);
                            item(ui, Some(Icon::Download), "Export to Project XML…", "", true, Action::ExportXml);
                            item(ui, None, "Export to spreadsheet (CSV)…", "", true, Action::ExportCsv);
                            item(ui, Some(Icon::Calendar), "Export to calendar (.ics)…", "", true, Action::ExportIcs);
                            item(ui, Some(Icon::Link), "Share link…", "", true, Action::ShareLink);
                            item(ui, Some(Icon::Sparkle), "Open the sample project", "", true, Action::LoadSample);
                            separator(ui);
                            heading(ui, "Edit");
                            item(ui, Some(Icon::Undo), "Undo", "⌘Z", can_undo, Action::Undo);
                            item(ui, Some(Icon::Redo), "Redo", "⇧⌘Z", can_redo, Action::Redo);
                            separator(ui);
                            item(ui, Some(Icon::Cut), "Cut", "⌘X", task_sel, Action::Cut);
                            item(ui, Some(Icon::Copy), "Copy", "⌘C", task_sel, Action::Copy);
                            item(ui, Some(Icon::Paste), "Paste", "⌘V", can_paste, Action::Paste);
                            item(ui, Some(Icon::Copy), "Duplicate", "⌘D", task_sel, Action::Duplicate);
                            separator(ui);
                            heading(ui, "Project");
                            item(ui, Some(Icon::Info), "Project details…", "", true, Action::ProjectInfo);
                            item(ui, Some(Icon::Clock), "Working time and holidays…", "", true, Action::WorkingTime);
                            item(ui, Some(Icon::Flag), "Save baseline", "", true, Action::SetBaseline);
                            item(ui, None, "Clear baseline", "", true, Action::ClearBaseline);
                            item(ui, Some(Icon::People), "Add a person", "", true, Action::AddResource);
                            separator(ui);
                            heading(ui, "Insights");
                            item(ui, Some(Icon::Target), "Odds of finishing on time…", "", true, Action::ShowForecast);
                            item(ui, Some(Icon::Flag), "Get back on track…", "", true, Action::Rescue);
                            item(ui, Some(Icon::Note), "Status report…", "", true, Action::StatusReport);
                            if !ON_WEB {
                                item(ui, Some(Icon::Clock), "Time machine…", "", true, Action::ShowHistory);
                            }
                            item(ui, Some(Icon::Layers), "Compare with another file…", "", true, Action::CompareFile);
                            item(ui, None, "Merge changes from another copy…", "", true, Action::MergeFile);
                            separator(ui);
                            item(ui, Some(Icon::Command), "Command palette", "⌘K", true, Action::CommandPalette);
                            item(ui, Some(Icon::Help), "Help and shortcuts", "F1", true, Action::About);
                            if ON_WEB {
                                item(ui, Some(Icon::Download), "Get the desktop app…", "", true, Action::GetDesktop);
                            }
                        }
                        Menu::Settings => {
                            heading(ui, "Appearance");
                            for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
                                let ic = match mode {
                                    ThemeMode::Light => Icon::Sun,
                                    ThemeMode::Dark => Icon::Moon,
                                    ThemeMode::System => Icon::Auto,
                                };
                                if menu_item(ui, Some(ic), mode.label(), "", true, theme_mode == mode) {
                                    theme_pick = Some(mode);
                                }
                            }
                            heading(ui, "Text size");
                            for (z, label) in [(1.0f32, "Normal"), (1.15, "Large"), (1.3, "Extra large")] {
                                if menu_item(ui, None, label, "", true, (scale - z).abs() < 0.01) {
                                    scale_pick = Some(z);
                                }
                            }
                            separator(ui);
                            check_item(ui, "Simple mode", &mut simple_on);
                            if !cfg!(target_arch = "wasm32") {
                                separator(ui);
                                heading(ui, "Auto save");
                                let mut as_on = autosave != 0;
                                check_item(ui, "Save automatically", &mut as_on);
                                if as_on != (autosave != 0) {
                                    autosave_toggle = true;
                                }
                                for (secs, label) in [(1, "After every change"), (300, "Every 5 minutes"), (600, "Every 10 minutes"), (1800, "Every 30 minutes")] {
                                    if menu_item(ui, Some(Icon::Clock), label, "", true, autosave == secs) {
                                        autosave_pick = Some(secs);
                                    }
                                }
                            }
                            separator(ui);
                            heading(ui, "Show");
                            check_item(ui, "Summary cards", &mut cards);
                            check_item(ui, "Completed tasks", &mut done_on);
                            if !simple {
                                check_item(ui, "Critical path", &mut crit);
                                check_item(ui, "Baseline bars", &mut base);
                                check_item(ui, "Outline numbers", &mut wbs);
                                check_item(ui, "Overview strip on the timeline", &mut tl);
                            }
                            separator(ui);
                            item(ui, Some(Icon::ChevronDown), "Expand all", "", true, Action::ExpandAll);
                            item(ui, Some(Icon::ChevronRight), "Collapse all", "", true, Action::CollapseAll);
                            separator(ui);
                            heading(ui, "Grid columns");
                            for (c, title, shown) in &col_list {
                                let mut on = *shown;
                                check_item(ui, title, &mut on);
                                if on != *shown {
                                    col_toggles.push((*c, on));
                                }
                            }
                            item(ui, None, "Auto-fit all columns", "", true, Action::AutoFitColumns);
                            item(ui, None, "Reset column order", "", true, Action::ResetColumns);
                            // the browser always runs the newest version
                            if !cfg!(target_arch = "wasm32") {
                                separator(ui);
                                heading(ui, &format!("Updates  ·  version {}", crate::update::CURRENT));
                                item(ui, Some(Icon::Download), "Check for updates", "", true, Action::CheckForUpdates);
                                if crate::update::managed_by().is_none() {
                                    check_item(ui, "Install updates automatically", &mut auto_update);
                                }
                            }
                        }
                        Menu::Filter => {
                            ui.set_width(280.0);
                            heading(ui, "Quick filters");
                            if menu_item(ui, Some(Icon::Alert), "Overdue", "", true, grid_filter.due == Some(DueRange::Overdue)) {
                                grid_filter.due = Some(DueRange::Overdue);
                            }
                            if menu_item(ui, Some(Icon::Calendar), "Due this week", "", true, grid_filter.due == Some(DueRange::Week)) {
                                grid_filter.due = Some(DueRange::Week);
                            }
                            if menu_item(ui, Some(Icon::People), "No one assigned", "", true, grid_filter.person == Some(PersonPick::Nobody)) {
                                grid_filter.person = Some(PersonPick::Nobody);
                            }
                            if menu_item(ui, Some(Icon::Target), "Not started", "", true, grid_filter.status == Some(TaskProgress::NotStarted)) {
                                grid_filter.status = Some(TaskProgress::NotStarted);
                            }
                            if menu_item(ui, Some(Icon::Clock), "In progress", "", true, grid_filter.status == Some(TaskProgress::InProgress)) {
                                grid_filter.status = Some(TaskProgress::InProgress);
                            }
                            separator(ui);
                            heading(ui, "Status");
                            for (v, label) in [(None, "Any status"), (Some(TaskProgress::NotStarted), "Not started"), (Some(TaskProgress::InProgress), "In progress"), (Some(TaskProgress::Done), "Done")] {
                                if menu_item(ui, None, label, "", true, grid_filter.status == v) {
                                    grid_filter.status = v;
                                }
                            }
                            separator(ui);
                            heading(ui, "Due");
                            for (v, label) in [(None, "Any due date"), (Some(DueRange::Overdue), "Overdue"), (Some(DueRange::Today), "Due today"), (Some(DueRange::Week), "Due this week"), (Some(DueRange::Month), "Due in 30 days")] {
                                if menu_item(ui, None, label, "", true, grid_filter.due == v) {
                                    grid_filter.due = v;
                                }
                            }
                            separator(ui);
                            heading(ui, "Assigned to");
                            if person_item(ui, None, "Anyone", filter_total, grid_filter.person.is_none()) {
                                grid_filter.person = None;
                            }
                            if person_item(ui, None, "No one assigned", filter_nobody, grid_filter.person == Some(PersonPick::Nobody)) {
                                grid_filter.person = Some(PersonPick::Nobody);
                            }
                            for (name, label, n) in &filter_people {
                                let pick = PersonPick::Person(name.clone());
                                if person_item(ui, Some(name), label, *n, grid_filter.person.as_ref() == Some(&pick)) {
                                    grid_filter.person = Some(pick);
                                }
                            }
                            separator(ui);
                            heading(ui, "Show only");
                            let mut crit = grid_filter.critical;
                            check_item(ui, "Critical path", &mut crit);
                            grid_filter.critical = crit;
                            let mut milestone = grid_filter.milestone;
                            check_item(ui, "Milestones", &mut milestone);
                            grid_filter.milestone = milestone;
                            let mut notes = grid_filter.notes;
                            check_item(ui, "Tasks with notes", &mut notes);
                            grid_filter.notes = notes;
                            separator(ui);
                            check_item(ui, "Completed tasks", &mut done_on);
                            separator(ui);
                            item(ui, Some(Icon::Close), "Clear filters", "", true, Action::ClearGridFilters);
                            item(ui, Some(Icon::Bookmark), "Save this view…", "", true, Action::SaveGridView);
                        }
                        Menu::Sort => {
                            heading(ui, "Sorted by");
                            if sort_rows.is_empty() {
                                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                                ui.painter().text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, "Outline order", rg(12.5), t.ink3);
                            }
                            for (k, (title, col)) in sort_rows.iter().enumerate() {
                                let label = format!("{}. {title}", k + 1);
                                item(ui, Some(Icon::Close), &label, "Remove", true, Action::RemoveGridSort(*col));
                            }
                            if sort_any {
                                separator(ui);
                                item(ui, Some(Icon::Close), "Clear the sort", "", true, Action::ClearGridSort);
                            }
                            separator(ui);
                            heading(ui, "Quick sort");
                            for (label, col) in [
                                ("Name (A–Z)", crate::grid::GCol::Name),
                                ("Start (earliest)", crate::grid::GCol::Start),
                                ("Finish (earliest)", crate::grid::GCol::Finish),
                                ("Duration (shortest)", crate::grid::GCol::Duration),
                                ("Person (A–Z)", crate::grid::GCol::Assigned),
                                ("Done (least first)", crate::grid::GCol::Pct),
                            ] {
                                item(ui, Some(Icon::Sort), label, "", true, Action::SortGrid(col, false, false));
                            }
                            for (label, col) in [
                                ("Finish (latest)", crate::grid::GCol::Finish),
                                ("Duration (longest)", crate::grid::GCol::Duration),
                            ] {
                                item(ui, Some(Icon::Sort), label, "", true, Action::SortGrid(col, true, false));
                            }
                            separator(ui);
                            if sort_any {
                                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
                                ui.painter().text(pos2(r.left() + 12.0, r.top() + 13.0), Align2::LEFT_CENTER, "Add more columns from a column's menu.", rg(12.0), t.ink3);
                                ui.painter().text(pos2(r.left() + 12.0, r.top() + 32.0), Align2::LEFT_CENTER, "Sorting flattens the outline.", rg(12.0), t.ink3);
                            }
                        }
                        Menu::Group => {
                            heading(ui, "Group tasks by");
                            for (g, label, key) in [
                                (GridGroup::None, "None", "Outline"),
                                (GridGroup::Phase, "Phase", "Summaries"),
                                (GridGroup::Person, "Person", "First assigned"),
                                (GridGroup::Status, "Status", "Progress"),
                            ] {
                                if menu_item(ui, Some(if g == GridGroup::None { Icon::Grid } else { Icon::GroupBy }), label, key, true, grid_group == g) {
                                    grid_group = g;
                                }
                            }
                            separator(ui);
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
                            ui.painter().text(pos2(r.left() + 12.0, r.top() + 14.0), Align2::LEFT_CENTER, "Work tasks only; summaries are left out.", rg(12.0), t.ink3);
                            ui.painter().text(pos2(r.left() + 12.0, r.top() + 33.0), Align2::LEFT_CENTER, "Multi-person tasks use their first person.", rg(12.0), t.ink3);
                        }
                        Menu::Views => {
                            heading(ui, "Saved views");
                            item(ui, Some(Icon::Plus), "Save this view…", "", true, Action::SaveGridView);
                            if saved_views.is_empty() {
                                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
                                ui.painter().text(pos2(r.left() + 12.0, r.top() + 14.0), Align2::LEFT_CENTER, "No saved views yet.", rg(12.5), t.ink3);
                                ui.painter().text(pos2(r.left() + 12.0, r.top() + 33.0), Align2::LEFT_CENTER, "Set filters, sort or grouping, then save.", rg(12.0), t.ink3);
                            } else {
                                separator(ui);
                                for (k, name) in saved_views.iter().enumerate() {
                                    match view_item(ui, name, k) {
                                        Some(ViewChoice::Apply(k)) => view_apply = Some(k),
                                        Some(ViewChoice::Delete(k)) => view_delete = Some(k),
                                        None => {}
                                    }
                                }
                            }
                        }
                        Menu::Columns => {
                            heading(ui, "Sort by name");
                            item(ui, Some(Icon::Sort), "Name (A–Z)", "", true, Action::SortGrid(crate::grid::GCol::Name, false, false));
                            item(ui, None, "Name (Z–A)", "", true, Action::SortGrid(crate::grid::GCol::Name, true, false));
                            separator(ui);
                            item(ui, None, "Auto-fit all columns", "", true, Action::AutoFitColumns);
                            separator(ui);
                            heading(ui, "Show columns");
                            for (c, title, shown) in &col_list {
                                let mut on = *shown;
                                check_item(ui, title, &mut on);
                                if on != *shown {
                                    col_toggles.push((*c, on));
                                }
                            }
                            separator(ui);
                            item(ui, None, "Reset column order", "", true, Action::ResetColumns);
                        }
                        Menu::Column(c) => {
                            if let Some((_, desc)) = column_sort {
                                item(ui, Some(Icon::Sort), if desc { "Sorted, reverse" } else { "Sorted" }, "", false, Action::ClearGridSort);
                                item(ui, None, "Turn the sort around", "", true, Action::ReverseGridSort(c));
                                item(ui, Some(Icon::Close), "Remove this sort", "", true, Action::RemoveGridSort(c));
                            } else {
                                item(ui, Some(Icon::Sort), "Sort ascending", "", true, Action::SortGrid(c, false, false));
                                item(ui, None, "Sort descending", "", true, Action::SortGrid(c, true, false));
                                if !sort_rows.is_empty() {
                                    item(ui, None, "Add to the sort", "", true, Action::SortGrid(c, false, true));
                                    item(ui, None, "Add to the sort, largest first", "", true, Action::SortGrid(c, true, true));
                                }
                            }
                            separator(ui);
                            let pos = visible_cols.iter().position(|x| *x == c).unwrap_or(0);
                            let last = visible_cols.len().saturating_sub(1);
                            item(ui, Some(Icon::ChevronLeft), "Move left", "", pos > 0, Action::MoveColumn(c, pos.saturating_sub(1)));
                            item(ui, Some(Icon::ChevronRight), "Move right", "", pos < last, Action::MoveColumn(c, pos + 1));
                            item(ui, None, "Move to the start", "", pos > 0, Action::MoveColumn(c, 0));
                            item(ui, None, "Move to the end", "", pos < last, Action::MoveColumn(c, last));
                            separator(ui);
                            item(ui, None, "Auto-fit width", "", true, Action::AutoFitColumn(c));
                            item(ui, Some(Icon::Close), "Hide this column", "", true, Action::ShowColumn(c, false));
                            item(ui, None, "Reset column order", "", true, Action::ResetColumns);
                            separator(ui);
                            heading(ui, "Show columns");
                            for (oc, title, shown) in &col_list {
                                let mut on = *shown;
                                check_item(ui, title, &mut on);
                                if on != *shown {
                                    col_toggles.push((*oc, on));
                                }
                            }
                            separator(ui);
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                            ui.painter().text(
                                pos2(r.left() + 12.0, r.center().y),
                                Align2::LEFT_CENTER,
                                "Tip: drag a header to move it, drag its edge to resize it",
                                rg(12.0),
                                t.ink3,
                            );
                        }
                        Menu::Row(_) => {
                            item(ui, Some(Icon::Info), "Open details", "⇧F2", true, Action::TaskInfo);
                            item(ui, Some(Icon::Timeline), "Show on the timeline", "", true, Action::ScrollToTask);
                            item(ui, Some(Icon::Note), "Notes…", "", true, Action::Notes);
                            item(ui, Some(Icon::People), "Assign people…", "", true, Action::AssignResources);
                            separator(ui);
                            item(ui, Some(Icon::Copy), "Duplicate", "⌘D", true, Action::Duplicate);
                            item(ui, Some(Icon::Copy), "Copy", "⌘C", true, Action::Copy);
                            item(ui, Some(Icon::Cut), "Cut", "⌘X", true, Action::Cut);
                            item(ui, Some(Icon::Paste), "Paste", "⌘V", can_paste, Action::Paste);
                            separator(ui);
                            item(ui, Some(Icon::Check), "Mark complete", "", has_sel, Action::Percent(100));
                            item(ui, None, "Mark in progress (50%)", "", has_sel, Action::Percent(50));
                            item(ui, None, "Mark not started", "", has_sel, Action::Percent(0));
                            separator(ui);
                            item(ui, Some(Icon::Plus), "Insert task above", "⌘I", true, Action::InsertTask);
                            item(ui, Some(Icon::Milestone), "Insert milestone above", "", true, Action::InsertMilestone);
                            item(ui, Some(Icon::Layers), "Group under a summary task", "", true, Action::InsertSummary);
                            item(ui, Some(Icon::Indent), "Make subtask (indent)", "Tab", true, Action::Indent);
                            item(ui, Some(Icon::Outdent), "Promote (outdent)", "⇧Tab", true, Action::Outdent);
                            item(ui, None, "Move up", "⌥⇧↑", true, Action::MoveUp);
                            item(ui, None, "Move down", "⌥⇧↓", true, Action::MoveDown);
                            item(ui, Some(Icon::Link), "Link selected tasks", "⌘L", true, Action::Link);
                            item(ui, Some(Icon::Unlink), "Remove links", "", true, Action::Unlink);
                            if !simple {
                                item(ui, None, "Schedule manually", "", true, Action::SetMode(TaskMode::Manual));
                                item(ui, None, "Schedule automatically", "", true, Action::SetMode(TaskMode::Auto));
                            }
                            separator(ui);
                            if danger_item(ui, "Delete task", "⌫") {
                                delete = true;
                            }
                        }
                        Menu::BoardPeople => {
                            heading(ui, "Show cards for");
                            for (k, (choice, name, n)) in board_people.iter().enumerate() {
                                if k == 1 || *choice == BoardPeople::Nobody {
                                    separator(ui);
                                }
                                let who = match choice {
                                    BoardPeople::Person(_) => Some(name.as_str()),
                                    _ => None,
                                };
                                if person_item(ui, who, name, *n, *choice == board_pick) {
                                    board_choice = Some(*choice);
                                    close = true;
                                }
                            }
                        }
                        Menu::Attention => {
                            ui.set_width(340.0);
                            heading(ui, "Needs attention");
                            if issue_list.is_empty() {
                                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                                icon(ui.painter(), Icon::Check, pos2(r.left() + 20.0, r.center().y), 15.0, t.success);
                                ui.painter().text(pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, "Nothing needs attention. Nice!", md(13.0), t.ink);
                            }
                            for (k, (text, fixes)) in issue_list.iter().enumerate() {
                                if k > 0 {
                                    separator(ui);
                                }
                                Frame::NONE.inner_margin(Margin { left: 12, right: 10, top: 8, bottom: 8 }).show(ui, |ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                    ui.label(RichText::new(text).font(rg(13.0)).color(t.ink));
                                    ui.horizontal_wrapped(|ui| {
                                        for (k2, (label, act)) in fixes.iter().enumerate() {
                                            let (fill, ink) = if k2 == 0 { (t.accent_soft, t.accent_ink) } else { (t.chip, t.ink2) };
                                            let b = Button::new(RichText::new(label).font(md(12.5)).color(ink)).fill(fill).stroke(Stroke::NONE).corner_radius(7.0);
                                            if ui.add(b).clicked() {
                                                acts.push(act.clone());
                                                close = true;
                                            }
                                        }
                                    });
                                });
                            }
                        }
                    }
                    });
                });
        });
        if let Some(k) = view_apply {
            acts.push(Action::ApplyGridView(k));
            close = true;
        }
        if let Some(k) = view_delete {
            acts.push(Action::DeleteGridView(k));
            close = true;
        }
        if let Some(m) = theme_pick {
            acts.push(Action::SetTheme(m));
        }
        if let Some(z) = scale_pick {
            acts.push(Action::SetScale(z));
        }
        if simple_on != simple {
            acts.push(Action::ToggleSimple);
        }
        if let Some(m) = autosave_pick {
            acts.push(Action::SetAutoSave(m));
        } else if autosave_toggle {
            acts.push(Action::ToggleAutoSave);
        }
        if delete {
            acts.push(Action::Delete);
            close = true;
        }
        if let Some(c) = board_choice {
            self.board_people = c;
            self.board_scroll = 0.0;
        }
        self.show_critical = crit;
        self.show_baseline = base;
        self.show_wbs = wbs;
        self.show_timeline = tl;
        if cards == self.prefs.hide_summary {
            acts.push(Action::ToggleSummaryCards);
        }
        if done_on == self.prefs.hide_done {
            acts.push(Action::ToggleDoneTasks);
        }
        if auto_update == self.prefs.manual_updates {
            acts.push(Action::ToggleAutoUpdate);
        }
        for (c, on) in col_toggles {
            acts.push(Action::ShowColumn(c, on));
        }
        let grid_changed = grid_filter != self.grid_filter || grid_group != self.prefs.grid_group || grid_sort != self.prefs.grid_sort;
        if grid_changed {
            self.grid_filter = grid_filter;
            self.prefs.grid_group = grid_group;
            self.prefs.grid_sort = grid_sort;
            if grid_group != grid_group_before {
                self.grid_groups_closed.clear();
            }
            let shown = self.grid_task_rows();
            self.sel.retain(|i| shown.contains(i));
            self.grid_scroll_y = 0.0;
            self.save_prefs();
        }
        let rect = area.response.rect;
        let (pressed, pos, esc) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos(), i.key_pressed(Key::Escape)));
        if esc || (pressed && pos.map(|p| !rect.contains(p)).unwrap_or(false)) {
            close = true;
        }
        if close {
            self.menu = None;
        }
        self.actions.extend(acts);
    }

    // ---- command palette ----

    fn palette_items(&self, q: &str) -> Vec<PalItem> {
        let mut out: Vec<(i32, PalItem)> = vec![];
        let q = q.trim().to_lowercase();
        let mut add = |group: &'static str, label: &str, detail: &str, icon: Icon, kind: PalKind, boost: i32| {
            let detail = &keys(detail);
            if let Some(s) = fuzzy(label, &q).or_else(|| fuzzy(detail, &q).map(|s| s / 3)) {
                out.push((s + boost, PalItem { group, label: label.to_string(), detail: detail.to_string(), icon, kind }));
            }
        };
        for (k, (v, label, ic)) in NAV.iter().enumerate() {
            if self.simple() && !view_in_simple(*v) {
                continue;
            }
            add("Go to", &format!("{label} view"), &format!("⌘{}", k + 1), *ic, PalKind::Act(Action::SetView(*v)), 20);
        }
        add("Go to", "People view", "⌘8", Icon::People, PalKind::Act(Action::SetView(View::Resources)), 20);
        add("Go to", "Workload view", "", Icon::Chart, PalKind::Act(Action::SetView(View::Workload)), 20);
        if !ON_WEB {
            add("Go to", "Assistant", "⌘9", Icon::Chat, PalKind::Act(Action::SetView(View::Assistant)), 20);
        }
        let mut acts: Vec<(&str, &str, Icon, Action)> = vec![
            ("Odds of finishing on time (forecast)", "", Icon::Target, Action::ShowForecast),
            ("Get back on track (ways to meet a date)", "", Icon::Flag, Action::Rescue),
            ("Status report (copy or PDF)", "", Icon::Note, Action::StatusReport),
            ("Time machine: earlier versions", "", Icon::Clock, Action::ShowHistory),
            ("Compare with another file", "", Icon::Layers, Action::CompareFile),
            ("Merge changes from another copy", "", Icon::Layers, Action::MergeFile),
            ("New task", "⌘I", Icon::Plus, Action::InsertTask),
            ("New milestone", "", Icon::Milestone, Action::InsertMilestone),
            ("Group under a summary task", "", Icon::Layers, Action::InsertSummary),
            ("Duplicate selected tasks", "⌘D", Icon::Copy, Action::Duplicate),
            ("Copy selected tasks", "⌘C", Icon::Copy, Action::Copy),
            ("Cut selected tasks", "⌘X", Icon::Cut, Action::Cut),
            ("Paste tasks", "⌘V", Icon::Paste, Action::Paste),
            ("Mark complete", "", Icon::Check, Action::Percent(100)),
            ("Mark not started", "", Icon::Check, Action::Percent(0)),
            ("Indent task", "Tab", Icon::Indent, Action::Indent),
            ("Outdent task", "⇧Tab", Icon::Outdent, Action::Outdent),
            ("Link selected tasks", "⌘L", Icon::Link, Action::Link),
            ("Remove links", "", Icon::Unlink, Action::Unlink),
            ("Delete selected tasks", "⌫", Icon::Trash, Action::Delete),
            ("Task details", "⇧F2", Icon::Info, Action::TaskInfo),
            ("Search tasks", "⌘F", Icon::Search, Action::FocusSearch),
            ("Filter tasks…", "", Icon::Filter, Action::OpenMenu(Menu::Filter)),
            ("Sort tasks…", "", Icon::Sort, Action::OpenMenu(Menu::Sort)),
            ("Group tasks…", "", Icon::GroupBy, Action::OpenMenu(Menu::Group)),
            ("Saved views…", "", Icon::Bookmark, Action::OpenMenu(Menu::Views)),
            ("Toggle critical path", "", Icon::Target, Action::ToggleCritical),
            ("Toggle baseline bars", "", Icon::Flag, Action::ToggleBaseline),
            ("Toggle summary cards", "", Icon::Sparkle, Action::ToggleSummaryCards),
            ("Show or hide completed tasks", "", Icon::Check, Action::ToggleDoneTasks),
            ("Toggle sidebar", "⌘\\", Icon::Sidebar, Action::ToggleSidebar),
            ("Toggle auto save", "", Icon::Save, Action::ToggleAutoSave),
            ("Scroll to today", "", Icon::Today, Action::GoToToday),
            ("Zoom in", "⌘+", Icon::ZoomIn, Action::ZoomIn),
            ("Zoom out", "⌘−", Icon::ZoomOut, Action::ZoomOut),
            ("Show the whole project", "", Icon::Fit, Action::ZoomEntire),
            ("Expand all", "", Icon::ChevronDown, Action::ExpandAll),
            ("Collapse all", "", Icon::ChevronRight, Action::CollapseAll),
            ("Light theme", "", Icon::Sun, Action::SetTheme(ThemeMode::Light)),
            ("Dark theme", "", Icon::Moon, Action::SetTheme(ThemeMode::Dark)),
            ("Match system theme", "", Icon::Auto, Action::SetTheme(ThemeMode::System)),
            ("Save", "⌘S", Icon::Save, Action::Save),
            ("Save as…", "⇧⌘S", Icon::Save, Action::SaveAs),
            ("Open project…", "⌘O", Icon::Folder, Action::Open),
            ("New project", "⌘N", Icon::File, Action::New),
            ("Export to Project XML…", "", Icon::Download, Action::ExportXml),
            ("Export to CSV…", "", Icon::Download, Action::ExportCsv),
            ("Export to calendar (.ics)…", "", Icon::Calendar, Action::ExportIcs),
            ("Share a link to this plan…", "", Icon::Link, Action::ShareLink),
            ("Undo", "⌘Z", Icon::Undo, Action::Undo),
            ("Redo", "⇧⌘Z", Icon::Redo, Action::Redo),
            ("Project details", "", Icon::Info, Action::ProjectInfo),
            ("Working time and holidays", "", Icon::Clock, Action::WorkingTime),
            ("Save baseline", "", Icon::Flag, Action::SetBaseline),
            ("Clear baseline", "", Icon::Flag, Action::ClearBaseline),
            ("Add a person", "", Icon::People, Action::AddResource),
            ("Open the sample project", "", Icon::Sparkle, Action::LoadSample),
            ("Help and keyboard shortcuts", "F1", Icon::Help, Action::About),
            (if self.simple() { "Turn off Simple mode (show all tools)" } else { "Turn on Simple mode" }, "", Icon::Sparkle, Action::ToggleSimple),
            ("What needs attention?", "", Icon::Alert, Action::ShowAttention),
            ("Show the tips again", "", Icon::Help, Action::ShowTips),
            ("Check for updates", "", Icon::Download, Action::CheckForUpdates),
            ("Select all tasks", "⌘A", Icon::Check, Action::SelectAll),
            ("Scroll to the selected task", "⌃⇧F5", Icon::Timeline, Action::ScrollToTask),
        ];
        if ON_WEB {
            acts.retain(|a| !matches!(a.3, Action::ShowHistory));
            acts.push(("Get the desktop app", "", Icon::Download, Action::GetDesktop));
        }
        for (label, key, ic, a) in acts {
            add("Actions", label, key, ic, PalKind::Act(a), 0);
        }
        for (k, view) in self.prefs.saved_views.iter().enumerate() {
            add("Views", &format!("View: {}", view.name), "", Icon::Bookmark, PalKind::Act(Action::ApplyGridView(k)), 10);
        }
        add("Views", "Save this Grid view…", "", Icon::Bookmark, PalKind::Act(Action::SaveGridView), 0);
        add("Views", "Clear Grid filters, sort and grouping", "", Icon::Close, PalKind::Act(Action::ResetGridView), 0);
        add("Views", "Auto-fit all Grid columns", "", Icon::Fit, PalKind::Act(Action::AutoFitColumns), 0);
        if !q.is_empty() {
            for path in self.recent_files().into_iter().filter(|p| Some(p) != self.path.as_ref()) {
                let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let dir = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                add("Recent files", &format!("Open {name}"), &dir, Icon::Folder, PalKind::Act(Action::OpenPath(path)), 0);
            }
        }
        if !q.is_empty() {
            let wbs = self.proj.wbs_numbers();
            for (i, t) in self.proj.tasks.iter().enumerate() {
                let detail = format!("#{}  ·  {}  ·  {}", wbs.get(i).cloned().unwrap_or_default(), t.finish.format("%b %-d"), if t.percent >= 100 { "done".to_string() } else { format!("{}%", t.percent) });
                let ic = if t.summary { Icon::Layers } else if t.is_milestone() { Icon::Milestone } else if t.percent >= 100 { Icon::Check } else { Icon::Timeline };
                if let Some(s) = fuzzy(&t.name, &q) {
                    out.push((s + 40, PalItem { group: "Tasks", label: t.name.clone(), detail, icon: ic, kind: PalKind::Task(i) }));
                }
            }
        }
        out.sort_by(|a, b| b.0.cmp(&a.0));
        let mut items: Vec<PalItem> = out.into_iter().map(|x| x.1).take(40).collect();
        // keep each group together, groups ordered by their best match
        let mut order: Vec<&'static str> = vec![];
        for it in &items {
            if !order.contains(&it.group) {
                order.push(it.group);
            }
        }
        if q.is_empty() {
            order = vec!["Go to", "Actions"];
        }
        items.sort_by_key(|i| order.iter().position(|g| *g == i.group).unwrap_or(9));
        items
    }

    pub fn show_palette(&mut self, ctx: &Context) {
        let Some(mut pal) = self.palette.take() else { return };
        let t = th();
        let items = self.palette_items(&pal.query);
        let (up, down, enter) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter)));
        if !items.is_empty() {
            if up {
                pal.sel = pal.sel.checked_sub(1).unwrap_or(items.len() - 1);
            }
            if down {
                pal.sel = (pal.sel + 1) % items.len();
            }
        }
        pal.sel = pal.sel.min(items.len().saturating_sub(1));
        let mut chosen: Option<PalItem> = None;
        let screen = ctx.content_rect();
        let w = 620.0f32.min(screen.width() - 40.0);
        let area = Modal::default_area(Id::new("palette")).anchor(Align2::CENTER_TOP, vec2(0.0, (screen.height() * 0.12).max(40.0)));
        let modal = Modal::new(Id::new("palette"))
            .area(area)
            .backdrop_color(Color32::from_black_alpha(if t.dark { 140 } else { 70 }))
            .frame(Frame::NONE.fill(t.raised).stroke(Stroke::new(1.0, t.line)).corner_radius(16.0).shadow(epaint::Shadow { offset: [0, 24], blur: 60, spread: 0, color: Color32::from_black_alpha(if t.dark { 160 } else { 50 }) }))
            .show(ctx, |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                // input
                let (ir, _) = ui.allocate_exact_size(vec2(w, 58.0), Sense::hover());
                icon(ui.painter(), Icon::Search, pos2(ir.left() + 26.0, ir.center().y), 17.0, t.accent);
                let er = Rect::from_min_max(pos2(ir.left() + 46.0, ir.top() + 10.0), pos2(ir.right() - 70.0, ir.bottom() - 10.0));
                let r = ui.put(
                    er,
                    TextEdit::singleline(&mut pal.query)
                        .id(Id::new("palette_input"))
                        .frame(Frame::NONE)
                        .font(rg(17.0))
                        .hint_text(RichText::new("Type a command, view or task name…").color(t.ink3))
                        .margin(vec2(0.0, 0.0))
                        .vertical_align(Align::Center)
                        .desired_width(er.width()),
                );
                if !pal.focused {
                    r.request_focus();
                    pal.focused = true;
                }
                if r.changed() {
                    pal.sel = 0;
                }
                let kr = Rect::from_center_size(pos2(ir.right() - 34.0, ir.center().y), vec2(36.0, 22.0));
                ui.painter().rect(kr, 6.0, t.sunken, Stroke::new(1.0, t.line), StrokeKind::Inside);
                ui.painter().text(kr.center(), Align2::CENTER_CENTER, "esc", md(11.0), t.ink3);
                ui.painter().line_segment([pos2(ir.left(), ir.bottom()), pos2(ir.right(), ir.bottom())], Stroke::new(1.0, t.line));
                // results
                let max_h = (screen.height() * 0.55).min(440.0);
                ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add_space(6.0);
                    if items.is_empty() {
                        let (r, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, "Nothing matches – try another word", rg(14.0), t.ink3);
                    }
                    let mut last_group = "";
                    for (k, it) in items.iter().enumerate() {
                        if it.group != last_group {
                            last_group = it.group;
                            let (hr, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
                            caps(ui.painter(), pos2(hr.left() + 20.0, hr.center().y + 3.0), &it.group.to_uppercase(), t.ink3);
                        }
                        let (rr, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                        let rr = rr.shrink2(vec2(8.0, 1.0));
                        let sel = k == pal.sel;
                        if resp.hovered() && ui.input(|i| i.pointer.delta().length_sq() > 0.0) {
                            pal.sel = k;
                        }
                        if sel {
                            ui.painter().rect_filled(rr, 9.0, t.accent_soft);
                            if up || down {
                                ui.scroll_to_rect(rr, None);
                            }
                        }
                        let ic_bg = Rect::from_center_size(pos2(rr.left() + 22.0, rr.center().y), vec2(28.0, 28.0));
                        ui.painter().rect_filled(ic_bg, 7.0, if sel { t.surface } else { t.chip });
                        icon(ui.painter(), it.icon, ic_bg.center(), 14.0, if sel { t.accent } else { t.ink2 });
                        let dg = ui.painter().layout_no_wrap(it.detail.clone(), md(11.5), t.ink3);
                        let dw = dg.size().x;
                        let lg = trunc(ui.painter(), &it.label, if sel { md(14.0) } else { rg(14.0) }, if sel { t.accent_ink } else { t.ink }, rr.width() - 70.0 - dw - 20.0);
                        put(ui.painter(), pos2(rr.left() + 46.0, rr.center().y), lg, t.ink);
                        if !it.detail.is_empty() {
                            let kr = Rect::from_min_size(pos2(rr.right() - dw - 22.0, rr.center().y - 11.0), vec2(dw + 14.0, 22.0));
                            if it.group != "Tasks" {
                                ui.painter().rect(kr, 6.0, if sel { t.surface } else { t.sunken }, Stroke::new(1.0, t.line), StrokeKind::Inside);
                            }
                            ui.painter().galley(pos2(kr.left() + 7.0, kr.center().y - dg.size().y / 2.0), dg, t.ink3);
                        }
                        if resp.clicked() {
                            chosen = Some(it.clone());
                        }
                    }
                    ui.add_space(6.0);
                });
                // footer
                let (fr, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(Rect::from_min_max(fr.min, fr.max), CornerRadius { nw: 0, ne: 0, sw: 16, se: 16 }, t.sunken);
                p.line_segment([fr.left_top(), fr.right_top()], Stroke::new(1.0, t.line));
                let mut x = fr.left() + 18.0;
                for (k, l) in [("↑↓", "to move"), ("↵", "to run"), ("esc", "to close")] {
                    let g = p.layout_no_wrap(k.to_string(), md(11.0), t.ink2);
                    let kr = Rect::from_min_size(pos2(x, fr.center().y - 10.0), vec2(g.size().x + 12.0, 20.0));
                    p.rect(kr, 5.0, t.surface, Stroke::new(1.0, t.line), StrokeKind::Inside);
                    p.galley(pos2(kr.left() + 6.0, kr.center().y - g.size().y / 2.0), g, t.ink2);
                    let lg = p.layout_no_wrap(l.to_string(), rg(12.0), t.ink3);
                    let lw = lg.size().x;
                    p.galley(pos2(kr.right() + 6.0, fr.center().y - lg.size().y / 2.0), lg, t.ink3);
                    x = kr.right() + 6.0 + lw + 16.0;
                }
            });
        if enter {
            chosen = items.get(pal.sel).cloned();
        }
        if let Some(it) = chosen {
            match it.kind {
                PalKind::Act(a) => self.actions.push(a),
                PalKind::Task(i) => self.actions.push(Action::RevealTask(i)),
            }
            return;
        }
        if modal.should_close() {
            return;
        }
        self.palette = Some(pal);
    }

    /// Short message at the bottom of the window when something happened.
    pub fn toast(&mut self, ctx: &Context) {
        let t = th();
        let now = ctx.input(|i| i.time);
        if self.status != self.toast_text || self.offer_undo {
            self.toast_text = self.status.clone();
            self.toast_at = now;
            self.toast_undo = std::mem::take(&mut self.offer_undo);
        }
        // after deleting things the message stays longer and offers Undo
        let life = if self.toast_undo { 8.0 } else { 5.0 };
        let age = now - self.toast_at;
        if self.toast_text.is_empty() || self.toast_text == "Ready" || age > life {
            return;
        }
        ctx.request_repaint();
        let alpha = if age > life - 0.4 { ((life - age) / 0.4) as f32 } else if age < 0.15 { (age / 0.15) as f32 } else { 1.0 };
        let rise = if age < 0.15 { (1.0 - (age / 0.15) as f32) * 10.0 } else { 0.0 };
        let screen = ctx.content_rect();
        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("toast")));
        let low = self.toast_text.to_lowercase();
        let (ic, ic_col) = if low.contains("warning") || low.contains("isn't") || low.contains("can't") || low.contains("loop") {
            (Icon::Alert, t.warn)
        } else if low.starts_with("saved") || low.starts_with("opened") || low.starts_with("linked") || low.starts_with("exported") || low.contains("saved") {
            (Icon::Check, t.success)
        } else {
            (Icon::Info, t.accent_ink)
        };
        let bg = if t.dark { t.raised } else { t.ink };
        let fg = if t.dark { t.ink } else { t.surface };
        let undo_w = if self.toast_undo { 76.0 } else { 0.0 };
        let g = p.layout(self.toast_text.clone(), md(13.5), fg, 560.0f32.min(screen.width() - 24.0 - 62.0 - undo_w));
        let size = g.size() + vec2(62.0 + undo_w, 24.0);
        let center_x = screen.center().x + self.sidebar_width() / 2.0;
        let r = Rect::from_center_size(pos2(center_x, screen.bottom() - 36.0 - size.y / 2.0 + rise), size);
        let sh = epaint::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha((60.0 * alpha) as u8) };
        p.add(sh.as_shape(r, CornerRadius::same(12)));
        p.rect(r, 12.0, bg.gamma_multiply(alpha), Stroke::new(1.0, if t.dark { t.line_strong.gamma_multiply(alpha) } else { Color32::TRANSPARENT }), StrokeKind::Inside);
        let ic_c = pos2(r.left() + 24.0, r.center().y);
        p.circle_filled(ic_c, 11.0, ic_col.gamma_multiply(alpha * 0.2));
        icon(&p, ic, ic_c, 13.0, ic_col.gamma_multiply(alpha));
        p.galley(pos2(r.left() + 44.0, r.center().y - g.size().y / 2.0), g, fg.gamma_multiply(alpha));
        if self.toast_undo {
            let br = Rect::from_min_max(pos2(r.right() - undo_w - 6.0, r.top() + 6.0), pos2(r.right() - 6.0, r.bottom() - 6.0));
            let mut clicked = false;
            let mut hovered = false;
            Area::new(Id::new("toast_undo")).order(Order::Tooltip).fixed_pos(br.min).show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(br.size(), Sense::click());
                hovered = resp.hovered();
                clicked = resp.clicked();
            });
            if hovered {
                p.rect_filled(br, 8.0, fg.gamma_multiply(alpha * 0.12));
                self.toast_at = now - 1.0; // keep it up while the pointer is on it
            }
            p.text(br.center(), Align2::CENTER_CENTER, "Undo", sb(13.5), t.accent_ink.gamma_multiply(alpha));
            if clicked {
                self.actions.push(Action::Undo);
                self.toast_undo = false;
                self.toast_at = now - life;
            }
        }
    }
}

impl PlanApp {
    /// Card at the bottom right about a new version: downloading, ready to restart, or available.
    pub fn update_card(&mut self, ctx: &Context) {
        use crate::update::{Phase, CURRENT};
        if self.dialog.is_some() || self.palette.is_some() {
            return;
        }
        let t = th();
        let mut buttons: Vec<(&str, Btn, Action)> = vec![];
        let mut progress = None;
        let mut closable = true;
        let (ic, ic_col, title, body) = match self.updater.phase() {
            Phase::Idle | Phase::Checking => return,
            Phase::Downloading { version, got, total } => {
                closable = false;
                progress = Some(if total > 0 { (got as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 });
                let mb = |b: u64| b as f64 / 1_048_576.0;
                let size = if total > 0 { format!("{:.1} of {:.1} MB", mb(got), mb(total)) } else { format!("{:.1} MB", mb(got)) };
                (Icon::Download, t.accent, format!("Downloading PlanDeck {version}"), size)
            }
            Phase::Installed(r) => {
                buttons.push(("Restart now", Btn::Primary, Action::RestartToUpdate));
                buttons.push(("Later", Btn::Ghost, Action::DismissUpdate));
                buttons.push(("What's new", Btn::Ghost, Action::OpenUpdatePage));
                let save = if self.dirty { " You'll be asked to save your changes first." } else { "" };
                (Icon::Sparkle, t.success, format!("PlanDeck {} is ready", r.version), format!("Restart PlanDeck to start using the new version.{save}"))
            }
            Phase::Available(r) => {
                if r.can_install {
                    buttons.push(("Update", Btn::Primary, Action::InstallUpdate));
                } else {
                    buttons.push(("Download", Btn::Primary, Action::OpenUpdatePage));
                }
                buttons.push(("Skip this version", Btn::Ghost, Action::SkipUpdate));
                (Icon::Download, t.accent, format!("PlanDeck {} is available", r.version), format!("You have version {CURRENT}."))
            }
            Phase::Failed { msg, .. } => {
                buttons.push(("Download it yourself", Btn::Primary, Action::OpenUpdatePage));
                (Icon::Alert, t.warn, "Couldn't update PlanDeck".to_string(), msg)
            }
        };
        let w = 316.0;
        let text_w = w - 44.0;
        let mut acts = vec![];
        Area::new(Id::new("update_card")).order(Order::Foreground).anchor(Align2::RIGHT_BOTTOM, vec2(-PAD, -PAD)).show(ctx, |ui| {
            Frame::NONE
                .fill(t.raised)
                .stroke(Stroke::new(1.0, t.line))
                .corner_radius(12.0)
                .shadow(epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(if t.dark { 150 } else { 34 }) })
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    let p = ui.painter().clone();
                    let tg = p.layout(title.clone(), sb(14.0), t.ink, text_w - if closable { 24.0 } else { 0.0 });
                    let bg = p.layout(body.clone(), rg(12.5), t.ink2, text_w);
                    let mut h = tg.size().y + 4.0 + bg.size().y;
                    if progress.is_some() {
                        h += 14.0;
                    }
                    if !buttons.is_empty() {
                        h += 14.0 + 30.0;
                    }
                    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    let ic_c = pos2(r.left() + 14.0, r.top() + 12.0);
                    p.circle_filled(ic_c, 14.0, ic_col.gamma_multiply(0.16));
                    icon(&p, ic, ic_c, 15.0, ic_col);
                    let x = r.left() + 44.0;
                    let mut y = r.top();
                    let th_ = tg.size().y;
                    p.galley(pos2(x, y), tg, t.ink);
                    y += th_ + 4.0;
                    let bh = bg.size().y;
                    p.galley(pos2(x, y), bg, t.ink2);
                    y += bh;
                    if closable {
                        let cr = Rect::from_center_size(pos2(r.right() - 10.0, r.top() + 9.0), vec2(24.0, 24.0));
                        if draw_button(ui, cr, Id::new("update_close"), Btn::Ghost, Some(Icon::Close), "", true, false).on_hover_text("Hide").clicked() {
                            acts.push(Action::DismissUpdate);
                        }
                    }
                    if let Some(f) = progress {
                        let pr = Rect::from_min_max(pos2(x, y + 8.0), pos2(r.right(), y + 14.0));
                        p.rect_filled(pr, 3.0, t.line);
                        p.rect_filled(Rect::from_min_max(pr.min, pos2(pr.left() + pr.width() * f, pr.bottom())), 3.0, t.accent);
                        ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    }
                    let mut bx = x;
                    for (k, (label, kind, act)) in buttons.iter().enumerate() {
                        let bw = button_width_sized(&p, None, label, 30.0, BTN_FONT);
                        if bx + bw > r.right() + 1.0 {
                            break;
                        }
                        let br = Rect::from_min_size(pos2(bx, r.bottom() - 30.0), vec2(bw, 30.0));
                        if draw_button(ui, br, Id::new(("update_btn", k)), *kind, None, label, true, false).clicked() {
                            acts.push(act.clone());
                        }
                        bx += bw + 6.0;
                    }
                });
        });
        self.actions.extend(acts);
    }
}

fn heading(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    caps(ui.painter(), pos2(r.left() + 10.0, r.center().y + 3.0), &text.to_uppercase(), th().ink3);
}

fn separator(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 11.0), Sense::hover());
    ui.painter().line_segment([pos2(r.left() + 4.0, r.center().y), pos2(r.right() - 4.0, r.center().y)], Stroke::new(1.0, th().line));
}

fn menu_item(ui: &mut Ui, ic: Option<Icon>, label: &str, key: &str, enabled: bool, checked: bool) -> bool {
    let t = th();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let p = ui.painter();
    if checked {
        p.rect_filled(r, 7.0, t.accent_soft);
    } else if resp.hovered() && enabled {
        p.rect_filled(r, 7.0, t.hover);
    }
    let col = if !enabled { t.ink3 } else if checked { t.accent_ink } else { t.ink };
    if let Some(i) = ic {
        icon(p, i, pos2(r.left() + 18.0, r.center().y), 14.0, if !enabled { t.ink3 } else if checked { t.accent } else { t.ink2 });
    }
    p.text(pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, label, rg(13.5), col);
    if checked {
        check_mark(p, pos2(r.right() - 16.0, r.center().y), 4.5, Stroke::new(1.8, t.accent));
    } else if !key.is_empty() {
        p.text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, key, md(11.5), t.ink3);
    }
    enabled && resp.clicked()
}

/// A menu row for a person (with their avatar) or a group of people (with the people icon),
/// and how many cards it would show.
/// What a saved-view row wants to do.
enum ViewChoice {
    Apply(usize),
    Delete(usize),
}

/// A saved-view row: click the name to apply it, or the bin to delete it.
fn view_item(ui: &mut Ui, name: &str, k: usize) -> Option<ViewChoice> {
    let t = th();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 7.0, t.hover);
    }
    icon(p, Icon::Bookmark, pos2(r.left() + 18.0, r.center().y), 14.0, t.ink2);
    let g = trunc(p, name, rg(13.5), t.ink, r.width() - 74.0);
    p.galley(pos2(r.left() + 36.0, r.center().y - g.size().y / 2.0), g, t.ink);
    let tr = Rect::from_center_size(pos2(r.right() - 17.0, r.center().y), vec2(28.0, 28.0));
    let del = ui.interact(tr, Id::new(("delete_view", k)), Sense::click());
    if del.hovered() {
        p.rect_filled(tr, 6.0, t.danger_soft);
    }
    icon(p, Icon::Trash, tr.center(), 13.0, if del.hovered() { t.danger } else { t.ink3 });
    if del.clicked() {
        Some(ViewChoice::Delete(k))
    } else if resp.clicked() {
        Some(ViewChoice::Apply(k))
    } else {
        None
    }
}

fn person_item(ui: &mut Ui, who: Option<&str>, label: &str, count: usize, checked: bool) -> bool {
    let t = th();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let p = ui.painter();
    if checked {
        p.rect_filled(r, 7.0, t.accent_soft);
    } else if resp.hovered() {
        p.rect_filled(r, 7.0, t.hover);
    }
    let c = pos2(r.left() + 18.0, r.center().y);
    match who {
        Some(name) => avatar(p, c, 10.0, name),
        None => icon(p, Icon::People, c, 14.0, if checked { t.accent } else { t.ink2 }),
    }
    let right = if checked { 52.0 } else { 34.0 };
    let col = if checked { t.accent_ink } else { t.ink };
    let g = trunc(p, label, rg(13.5), col, r.width() - 36.0 - right);
    p.galley(pos2(r.left() + 36.0, r.center().y - g.size().y / 2.0), g, col);
    let nx = if checked { r.right() - 34.0 } else { r.right() - 10.0 };
    p.text(pos2(nx, r.center().y), Align2::RIGHT_CENTER, count.to_string(), md(11.5), t.ink3);
    if checked {
        check_mark(p, pos2(r.right() - 16.0, r.center().y), 4.5, Stroke::new(1.8, t.accent));
    }
    resp.clicked()
}

fn danger_item(ui: &mut Ui, label: &str, key: &str) -> bool {
    let t = th();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 7.0, t.danger_soft);
    }
    icon(p, Icon::Trash, pos2(r.left() + 18.0, r.center().y), 14.0, t.danger);
    p.text(pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, label, rg(13.5), t.danger);
    p.text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, key, md(11.5), t.ink3);
    resp.clicked()
}

fn check_item(ui: &mut Ui, label: &str, value: &mut bool) {
    let t = th();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 7.0, t.hover);
    }
    // a small switch
    let sw = Rect::from_center_size(pos2(r.right() - 24.0, r.center().y), vec2(28.0, 16.0));
    p.rect_filled(sw, 8.0, if *value { t.accent } else { t.line_strong });
    let kx = if *value { sw.right() - 8.0 } else { sw.left() + 8.0 };
    p.circle_filled(pos2(kx, sw.center().y), 6.0, Color32::WHITE);
    p.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, label, rg(13.5), t.ink);
    if resp.clicked() {
        *value = !*value;
    }
}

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
