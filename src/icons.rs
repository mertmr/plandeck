//! Small line icons drawn with the painter, so they stay sharp at any scale and take the
//! theme's colours. Each icon is designed on a 16 x 16 grid centred on `c`.

use egui::*;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Grid, Board, Timeline, Tracking, Sheet, Calendar, Network, People,
    Plus, Search, Sun, Moon, Gear, Help, ChevronDown, ChevronRight, ChevronLeft,
    Save, Undo, Redo, Link, Unlink, Indent, Outdent, Trash, Check, Milestone,
    Info, Folder, File, Flag, Clock, Alert, Sidebar, Target, Layers, Coins,
    Command, Close, Note, ZoomIn, ZoomOut, Fit, Today, Download, Sparkle,
    /// Speech bubble (Assistant), three lines (phone menu), arrow, stop, auto theme.
    Chat, Menu, ArrowUp, Stop, Auto,
    /// List & clipboard tools: funnel, sort, ribbon, group, copy, cut, paste, bars.
    Filter, Sort, Bookmark, GroupBy, Copy, Cut, Paste, Chart,
}

#[derive(Clone, Copy)]
enum Op {
    Seg(f32, f32, f32, f32),
    Line(&'static [(f32, f32)]),
    Rect(f32, f32, f32, f32, f32),
    FillRect(f32, f32, f32, f32, f32),
    Circ(f32, f32, f32),
    Dot(f32, f32, f32),
    Arc(f32, f32, f32, f32, f32, usize),
}

fn ops(icon: Icon) -> Option<&'static [Op]> {
    use Op::*;
    match icon {
        Icon::Board => Some(&[Rect(-7.0, -6.5, -2.0, 6.5, 1.5), Rect(-1.0, -6.5, 4.0, 2.5, 1.5), Rect(5.0, -6.5, 7.5, -0.5, 1.0)]),
        Icon::Timeline => Some(&[FillRect(-7.0, -6.0, -1.0, -3.0, 1.5), FillRect(-3.0, -1.5, 4.0, 1.5, 1.5), FillRect(1.0, 3.0, 7.0, 6.0, 1.5)]),
        Icon::Tracking => Some(&[FillRect(-7.0, -6.0, 0.0, -3.5, 1.2), Seg(-6.0, -1.5, 2.0, -1.5), FillRect(-2.0, 1.5, 7.0, 4.0, 1.2), Seg(-1.0, 6.0, 7.0, 6.0)]),
        Icon::Sheet => Some(&[Rect(-7.0, -6.0, 7.0, 6.0, 2.0), Seg(-7.0, -2.0, 7.0, -2.0), Seg(-7.0, 2.0, 7.0, 2.0), Seg(-2.0, -6.0, -2.0, 6.0)]),
        Icon::Calendar => Some(&[Rect(-7.0, -5.5, 7.0, 6.5, 2.0), Seg(-7.0, -1.5, 7.0, -1.5), Seg(-3.5, -7.5, -3.5, -4.0), Seg(3.5, -7.5, 3.5, -4.0), Dot(-3.0, 2.5, 1.0), Dot(1.0, 2.5, 1.0)]),
        Icon::Network => Some(&[Rect(-7.5, -2.0, -3.5, 2.0, 1.0), Rect(3.5, -7.0, 7.5, -3.0, 1.0), Rect(3.5, 3.0, 7.5, 7.0, 1.0), Line(&[(-3.5, 0.0), (0.0, 0.0), (0.0, -5.0), (3.5, -5.0)]), Line(&[(0.0, 0.0), (0.0, 5.0), (3.5, 5.0)])]),
        Icon::People => Some(&[Circ(-2.0, -3.0, 2.8), Arc(-2.0, 7.0, 5.5, 1.05, 1.95, 14), Circ(5.0, -2.0, 2.2), Arc(5.5, 6.0, 3.8, 1.15, 1.85, 10)]),
        Icon::Plus => Some(&[Seg(-6.0, 0.0, 6.0, 0.0), Seg(0.0, -6.0, 0.0, 6.0)]),
        Icon::Search => Some(&[Circ(-1.5, -1.5, 5.0), Seg(2.2, 2.2, 6.5, 6.5)]),
        Icon::Help => Some(&[Circ(0.0, 0.0, 7.0), Arc(0.0, -2.0, 2.4, 1.0, 2.4, 12), Seg(0.8, 0.2, 0.0, 1.5), Dot(0.0, 4.2, 0.95)]),
        Icon::Filter => Some(&[Line(&[(-7.0, -5.5), (7.0, -5.5), (2.0, 0.5), (2.0, 6.5), (-2.0, 3.5), (-2.0, 0.5), (-7.0, -5.5)])]),
        Icon::Sort => Some(&[Seg(-7.0, -5.0, 0.0, -5.0), Seg(-7.0, 0.0, -3.0, 0.0), Seg(-7.0, 5.0, -5.0, 5.0), Seg(5.0, -6.0, 5.0, 6.0), Line(&[(2.0, 3.0), (5.0, 6.0), (8.0, 3.0)])]),
        Icon::Bookmark => Some(&[Line(&[(-5.0, -6.0), (5.0, -6.0), (5.0, 6.0), (0.0, 2.0), (-5.0, 6.0), (-5.0, -6.0)])]),
        Icon::GroupBy => Some(&[Seg(-7.0, -6.0, -4.0, -6.0), Seg(-4.0, -6.0, -4.0, 6.0), Seg(-4.0, 6.0, -7.0, 6.0), Seg(0.0, -4.0, 7.0, -4.0), Seg(0.0, 0.0, 7.0, 0.0), Seg(0.0, 4.0, 7.0, 4.0)]),
        Icon::Copy => Some(&[Rect(-6.5, -6.5, 3.5, 3.5, 2.0), Rect(-3.5, -3.5, 6.5, 6.5, 2.0)]),
        Icon::Cut => Some(&[Circ(-4.0, 4.5, 2.6), Circ(4.0, 4.5, 2.6), Line(&[(-2.6, 2.6), (2.8, -6.5)]), Line(&[(2.6, 2.6), (-2.8, -6.5)])]),
        Icon::Paste => Some(&[Rect(-6.0, -5.5, 6.0, 7.0, 2.0), Rect(-2.5, -7.5, 2.5, -3.5, 1.2)]),
        Icon::Chart => Some(&[Seg(-6.0, 6.0, -6.0, 0.0), Seg(-1.0, 6.0, -1.0, -4.0), Seg(4.0, 6.0, 4.0, -1.0), Seg(-7.0, 7.0, 7.0, 7.0)]),
        Icon::ChevronDown => Some(&[Line(&[(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)])]),
        Icon::ChevronRight => Some(&[Line(&[(-2.0, -4.0), (2.0, 0.0), (-2.0, 4.0)])]),
        Icon::ChevronLeft => Some(&[Line(&[(2.0, -4.0), (-2.0, 0.0), (2.0, 4.0)])]),
        Icon::Indent => Some(&[Seg(-7.0, -6.0, 7.0, -6.0), Seg(-1.0, -2.0, 7.0, -2.0), Seg(-1.0, 2.0, 7.0, 2.0), Seg(-7.0, 6.0, 7.0, 6.0), Line(&[(-7.0, -2.5), (-4.0, 0.0), (-7.0, 2.5)])]),
        Icon::Outdent => Some(&[Seg(-7.0, -6.0, 7.0, -6.0), Seg(-1.0, -2.0, 7.0, -2.0), Seg(-1.0, 2.0, 7.0, 2.0), Seg(-7.0, 6.0, 7.0, 6.0), Line(&[(-4.0, -2.5), (-7.0, 0.0), (-4.0, 2.5)])]),
        Icon::Trash => Some(&[Seg(-7.0, -4.5, 7.0, -4.5), Line(&[(-2.5, -4.5), (-2.0, -7.0), (2.0, -7.0), (2.5, -4.5)]), Line(&[(-5.5, -4.5), (-4.5, 7.0), (4.5, 7.0), (5.5, -4.5)]), Seg(-1.5, -1.5, -1.5, 4.0), Seg(1.5, -1.5, 1.5, 4.0)]),
        Icon::Check => Some(&[Line(&[(-6.0, 0.5), (-2.0, 4.5), (6.0, -4.5)])]),
        Icon::Milestone => Some(&[Line(&[(0.0, -7.0), (7.0, 0.0), (0.0, 7.0), (-7.0, 0.0), (0.0, -7.0)])]),
        Icon::Info => Some(&[Circ(0.0, 0.0, 7.0), Seg(0.0, -0.5, 0.0, 4.0), Dot(0.0, -3.5, 0.95)]),
        Icon::Folder => Some(&[Line(&[(-7.0, 6.0), (-7.0, -6.0), (-2.5, -6.0), (-0.5, -4.0), (7.0, -4.0), (7.0, 6.0), (-7.0, 6.0)]), Seg(-7.0, -1.0, 7.0, -1.0)]),
        Icon::File => Some(&[Line(&[(-5.5, -7.0), (2.0, -7.0), (5.5, -3.5), (5.5, 7.0), (-5.5, 7.0), (-5.5, -7.0)]), Line(&[(2.0, -7.0), (2.0, -3.5), (5.5, -3.5)])]),
        Icon::Flag => Some(&[Seg(-5.5, -7.0, -5.5, 7.5), Line(&[(-5.5, -6.5), (6.0, -6.5), (3.5, -3.0), (6.0, 0.5), (-5.5, 0.5)])]),
        Icon::Clock => Some(&[Circ(0.0, 0.0, 7.0), Line(&[(0.0, -4.0), (0.0, 0.0), (3.0, 2.0)])]),
        Icon::Alert => Some(&[Line(&[(0.0, -7.0), (7.5, 6.5), (-7.5, 6.5), (0.0, -7.0)]), Seg(0.0, -2.5, 0.0, 1.8), Dot(0.0, 4.2, 0.95)]),
        Icon::Menu => Some(&[Seg(-7.0, -5.0, 7.0, -5.0), Seg(-7.0, 0.0, 7.0, 0.0), Seg(-7.0, 5.0, 7.0, 5.0)]),
        Icon::Sidebar => Some(&[Rect(-7.0, -6.0, 7.0, 6.0, 2.0), Seg(-2.0, -6.0, -2.0, 6.0)]),
        Icon::Target => Some(&[Circ(0.0, 0.0, 7.0), Circ(0.0, 0.0, 3.8), Dot(0.0, 0.0, 1.2)]),
        Icon::Layers => Some(&[Line(&[(0.0, -7.0), (7.0, -3.5), (0.0, 0.0), (-7.0, -3.5), (0.0, -7.0)]), Line(&[(-7.0, 0.5), (0.0, 4.0), (7.0, 0.5)]), Line(&[(-7.0, 4.0), (0.0, 7.5), (7.0, 4.0)])]),
        Icon::Coins => Some(&[Circ(-1.5, -1.5, 5.2), Arc(1.5, 1.5, 5.2, -0.15, 0.85, 14), Seg(-1.5, -4.0, -1.5, 1.0)]),
        Icon::Close => Some(&[Seg(-5.0, -5.0, 5.0, 5.0), Seg(5.0, -5.0, -5.0, 5.0)]),
        Icon::Note => Some(&[Line(&[(-6.0, -7.0), (6.0, -7.0), (6.0, 3.0), (2.0, 7.0), (-6.0, 7.0), (-6.0, -7.0)]), Seg(-3.0, -3.0, 3.0, -3.0), Seg(-3.0, 0.5, 3.0, 0.5)]),
        Icon::ZoomIn => Some(&[Circ(-1.5, -1.5, 5.2), Seg(2.3, 2.3, 6.5, 6.5), Seg(-4.0, -1.5, 1.0, -1.5), Seg(-1.5, -4.0, -1.5, 1.0)]),
        Icon::ZoomOut => Some(&[Circ(-1.5, -1.5, 5.2), Seg(2.3, 2.3, 6.5, 6.5), Seg(-4.0, -1.5, 1.0, -1.5)]),
        Icon::Fit => Some(&[Line(&[(-7.0, -3.0), (-7.0, -7.0), (-3.0, -7.0)]), Line(&[(3.0, -7.0), (7.0, -7.0), (7.0, -3.0)]), Line(&[(7.0, 3.0), (7.0, 7.0), (3.0, 7.0)]), Line(&[(-3.0, 7.0), (-7.0, 7.0), (-7.0, 3.0)])]),
        Icon::Today => Some(&[Seg(0.0, -7.0, 0.0, 7.0), Dot(0.0, -5.0, 2.2)]),
        Icon::Download => Some(&[Seg(0.0, -7.0, 0.0, 3.0), Line(&[(-4.0, -1.0), (0.0, 3.0), (4.0, -1.0)]), Line(&[(-7.0, 3.5), (-7.0, 7.0), (7.0, 7.0), (7.0, 3.5)])]),
        Icon::Chat => Some(&[Line(&[(-7.0, -6.0), (7.0, -6.0), (7.0, 3.5), (-1.0, 3.5), (-4.5, 7.0), (-4.5, 3.5), (-7.0, 3.5), (-7.0, -6.0)]), Dot(-3.5, -1.25, 0.95), Dot(0.0, -1.25, 0.95), Dot(3.5, -1.25, 0.95)]),
        Icon::ArrowUp => Some(&[Seg(0.0, 6.5, 0.0, -6.0), Line(&[(-5.0, -1.0), (0.0, -6.5), (5.0, -1.0)])]),
        Icon::Stop => Some(&[FillRect(-4.5, -4.5, 4.5, 4.5, 1.5)]),
        Icon::Sparkle => Some(&[Line(&[(0.0, -7.5), (1.8, -1.8), (7.5, 0.0), (1.8, 1.8), (0.0, 7.5), (-1.8, 1.8), (-7.5, 0.0), (-1.8, -1.8), (0.0, -7.5)])]),
        Icon::Grid | Icon::Sun | Icon::Auto | Icon::Moon | Icon::Gear | Icon::Save | Icon::Undo | Icon::Redo | Icon::Link | Icon::Unlink | Icon::Command => None,
    }
}

fn arc(c: Pos2, r: f32, a0: f32, a1: f32, n: usize) -> Vec<Pos2> {
    (0..=n).map(|k| { let a = a0 + (a1 - a0) * k as f32 / n as f32; pos2(c.x + r * a.cos(), c.y + r * a.sin()) }).collect()
}

/// Draw `icon` centred at `c`; `s` is the icon size in points (16 is the design size).
pub fn draw(p: &Painter, icon: Icon, c: Pos2, s: f32, color: Color32) {
    let k = s / 16.0;
    let st = Stroke::new((1.45 * k).max(1.1), color);
    let pt = |x: f32, y: f32| pos2(c.x + x * k, c.y + y * k);
    let line = |pts: &[(f32, f32)]| p.add(Shape::line(pts.iter().map(|(x, y)| pt(*x, *y)).collect(), st));
    let seg = |a: (f32, f32), b: (f32, f32)| p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    let rect = |x0, y0, x1, y1| Rect::from_min_max(pt(x0, y0), pt(x1, y1));

    if let Some(list) = ops(icon) {
        for &op in list {
            match op {
                Op::Seg(x0, y0, x1, y1) => { seg((x0, y0), (x1, y1)); }
                Op::Line(pts) => { line(pts); }
                Op::Rect(x0, y0, x1, y1, r) => { p.rect_stroke(rect(x0, y0, x1, y1), r * k, st, StrokeKind::Middle); }
                Op::FillRect(x0, y0, x1, y1, r) => { p.rect_filled(rect(x0, y0, x1, y1), r * k, color); }
                Op::Circ(x, y, r) => { p.circle_stroke(pt(x, y), r * k, st); }
                Op::Dot(x, y, r) => { p.circle_filled(pt(x, y), r * k, color); }
                Op::Arc(x, y, r, a0, a1, n) => { p.add(Shape::line(arc(pt(x, y), r * k, a0 * PI, a1 * PI, n), st)); }
            }
        }
        return;
    }

    match icon {
        Icon::Grid => for y in [-5.0, 0.0, 5.0] {
            p.circle_filled(pt(-6.0, y), 1.1 * k, color);
            seg((-3.0, y), (7.0, y));
        },
        Icon::Sun => {
            p.circle_stroke(c, 3.2 * k, st);
            for i in 0..8 {
                let (sa, ca) = (i as f32 / 8.0 * TAU).sin_cos();
                seg((5.3 * ca, 5.3 * sa), (7.3 * ca, 7.3 * sa));
            }
        }
        Icon::Auto => {
            let r = 6.5 * k;
            p.circle_stroke(c, r, st);
            let mut half = arc(c, r, PI * 0.5, PI * 1.5, 24);
            half.push(pos2(c.x, c.y - r));
            p.add(Shape::convex_polygon(half, color, Stroke::NONE));
        }
        Icon::Moon => {
            let mut pts = arc(pt(0.0, 0.0), 6.5 * k, -PI * 0.35, PI * 1.35, 24);
            pts.extend(arc(pt(3.0, -2.5), 5.2 * k, PI * 0.95, -PI * 0.15, 18));
            pts.push(pts[0]);
            p.add(Shape::line(pts, st));
        }
        Icon::Gear => {
            p.circle_stroke(c, 2.4 * k, st);
            let pts = (0..=64).map(|i| {
                let a = i as f32 / 64.0 * TAU;
                let r = if ((a / TAU * 16.0).floor() as i32) % 2 == 0 { 7.0 } else { 5.4 } * k;
                pos2(c.x + r * a.cos(), c.y + r * a.sin())
            }).collect();
            p.add(Shape::line(pts, st));
        }
        Icon::Save => {
            line(&[(-6.5, -6.5), (3.5, -6.5), (6.5, -3.5), (6.5, 6.5), (-6.5, 6.5), (-6.5, -6.5)]);
            line(&[(-3.5, -6.5), (-3.5, -3.0), (2.5, -3.0), (2.5, -6.5)]);
            p.rect_stroke(rect(-3.5, 1.0, 3.5, 6.5), 0.5, st, StrokeKind::Middle);
        }
        Icon::Undo | Icon::Redo => {
            let f = if icon == Icon::Redo { -1.0 } else { 1.0 };
            let mut path = vec![pt(-6.0 * f, -3.0)];
            path.extend(arc(pt(0.0, 1.5), 4.5 * k, -PI * 0.5, PI * 0.5, 14).into_iter().map(|q| pos2(c.x + (q.x - c.x) * f + 1.5 * k * f, q.y)));
            path.push(pt(-3.0 * f, 6.0));
            p.add(Shape::line(path, st));
            line(&[(-3.0 * f, -6.0), (-6.0 * f, -3.0), (-3.0 * f, 0.0)]);
        }
        Icon::Link | Icon::Unlink => {
            let (s_, c_) = (-PI / 4.0).sin_cos();
            let rot = |q: Pos2, ctr: Pos2| { let d = q - ctr; pos2(ctr.x + d.x * c_ - d.y * s_, ctr.y + d.x * s_ + d.y * c_) };
            for ctr in [pt(-3.0, 3.0), pt(3.0, -3.0)] {
                let r = Rect::from_center_size(ctr, vec2(9.0 * k, 5.5 * k));
                let rad = r.height() / 2.0;
                let mut pts = arc(pos2(r.right() - rad, ctr.y), rad, -PI / 2.0, PI / 2.0, 10);
                pts.extend(arc(pos2(r.left() + rad, ctr.y), rad, PI / 2.0, PI * 1.5, 10));
                pts.push(pts[0]);
                p.add(Shape::line(pts.into_iter().map(|q| rot(q, ctr)).collect(), st));
            }
            if icon == Icon::Unlink { seg((-7.0, -7.0), (7.0, 7.0)); } else { seg((-1.8, 1.8), (1.8, -1.8)); }
        }
        Icon::Command => { p.text(c, Align2::CENTER_CENTER, "⌘", FontId::proportional(13.0 * k), color); }
        _ => unreachable!(),
    }
}
