//! Small line icons drawn with the painter, so they stay sharp at any scale and take the
//! theme's colours. Each icon is designed on a 16 x 16 grid centred on `c`.

use egui::*;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Grid,
    Board,
    Timeline,
    Tracking,
    Sheet,
    Calendar,
    Network,
    People,
    Plus,
    Search,
    Sun,
    Moon,
    Gear,
    Help,
    ChevronDown,
    ChevronRight,
    ChevronLeft,
    Save,
    Undo,
    Redo,
    Link,
    Unlink,
    Indent,
    Outdent,
    Trash,
    Check,
    Milestone,
    Info,
    Folder,
    File,
    Flag,
    Clock,
    Alert,
    Sidebar,
    Target,
    Layers,
    Coins,
    Command,
    Close,
    Note,
    ZoomIn,
    ZoomOut,
    Fit,
    Today,
    Download,
    Sparkle,
    /// A speech bubble: the Assistant.
    Chat,
    /// Three lines: opens the sidebar on a phone.
    Menu,
    ArrowUp,
    Stop,
    /// Half-filled circle: follow the system light/dark setting.
    Auto,
    /// A funnel: narrow the task list.
    Filter,
    /// Lines with an arrow: sort the task list.
    Sort,
    /// A ribbon: a saved view.
    Bookmark,
    /// Indented rows: group the task list.
    GroupBy,
    /// Two overlapping pages: copy.
    Copy,
    /// Scissors: cut.
    Cut,
    /// A clipboard: paste.
    Paste,
    /// Rising bars: how much work each person has.
    Chart,
}

fn arc(c: Pos2, r: f32, a0: f32, a1: f32, n: usize) -> Vec<Pos2> {
    (0..=n).map(|k| {
        let a = a0 + (a1 - a0) * k as f32 / n as f32;
        pos2(c.x + r * a.cos(), c.y + r * a.sin())
    }).collect()
}

fn rrect(p: &Painter, r: Rect, rad: f32, st: Stroke) {
    p.rect_stroke(r, rad, st, StrokeKind::Middle);
}

/// Draw `icon` centred at `c`; `s` is the icon size in points (16 is the design size).
pub fn draw(p: &Painter, icon: Icon, c: Pos2, s: f32, color: Color32) {
    let k = s / 16.0;
    let w = (1.45 * k).max(1.1);
    let st = Stroke::new(w, color);
    let pt = |x: f32, y: f32| pos2(c.x + x * k, c.y + y * k);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|(x, y)| pt(*x, *y)).collect(), st));
    };
    let seg = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    };
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pt(x0, y0), pt(x1, y1));
    match icon {
        Icon::Grid => {
            for (y, full) in [(-5.0, true), (0.0, true), (5.0, true)] {
                p.circle_filled(pt(-6.0, y), 1.1 * k, color);
                if full {
                    seg((-3.0, y), (7.0, y));
                }
            }
        }
        Icon::Board => {
            rrect(p, rect(-7.0, -6.5, -2.0, 6.5), 1.5 * k, st);
            rrect(p, rect(-1.0, -6.5, 4.0, 2.5), 1.5 * k, st);
            rrect(p, rect(5.0, -6.5, 7.5, -0.5), 1.0 * k, st);
        }
        Icon::Timeline => {
            p.rect_filled(rect(-7.0, -6.0, -1.0, -3.0), 1.5 * k, color);
            p.rect_filled(rect(-3.0, -1.5, 4.0, 1.5), 1.5 * k, color);
            p.rect_filled(rect(1.0, 3.0, 7.0, 6.0), 1.5 * k, color);
        }
        Icon::Tracking => {
            p.rect_filled(rect(-7.0, -6.0, 0.0, -3.5), 1.2 * k, color);
            seg((-6.0, -1.5), (2.0, -1.5));
            p.rect_filled(rect(-2.0, 1.5, 7.0, 4.0), 1.2 * k, color);
            seg((-1.0, 6.0), (7.0, 6.0));
        }
        Icon::Sheet => {
            rrect(p, rect(-7.0, -6.0, 7.0, 6.0), 2.0 * k, st);
            seg((-7.0, -2.0), (7.0, -2.0));
            seg((-7.0, 2.0), (7.0, 2.0));
            seg((-2.0, -6.0), (-2.0, 6.0));
        }
        Icon::Calendar => {
            rrect(p, rect(-7.0, -5.5, 7.0, 6.5), 2.0 * k, st);
            seg((-7.0, -1.5), (7.0, -1.5));
            seg((-3.5, -7.5), (-3.5, -4.0));
            seg((3.5, -7.5), (3.5, -4.0));
            p.circle_filled(pt(-3.0, 2.5), 1.0 * k, color);
            p.circle_filled(pt(1.0, 2.5), 1.0 * k, color);
        }
        Icon::Network => {
            rrect(p, rect(-7.5, -2.0, -3.5, 2.0), 1.0 * k, st);
            rrect(p, rect(3.5, -7.0, 7.5, -3.0), 1.0 * k, st);
            rrect(p, rect(3.5, 3.0, 7.5, 7.0), 1.0 * k, st);
            line(&[(-3.5, 0.0), (0.0, 0.0), (0.0, -5.0), (3.5, -5.0)]);
            line(&[(0.0, 0.0), (0.0, 5.0), (3.5, 5.0)]);
        }
        Icon::People => {
            p.circle_stroke(pt(-2.0, -3.0), 2.8 * k, st);
            p.add(Shape::line(arc(pt(-2.0, 7.0), 5.5 * k, PI * 1.05, PI * 1.95, 14), st));
            p.circle_stroke(pt(5.0, -2.0), 2.2 * k, st);
            p.add(Shape::line(arc(pt(5.5, 6.0), 3.8 * k, PI * 1.15, PI * 1.85, 10), st));
        }
        Icon::Plus => {
            seg((-6.0, 0.0), (6.0, 0.0));
            seg((0.0, -6.0), (0.0, 6.0));
        }
        Icon::Search => {
            p.circle_stroke(pt(-1.5, -1.5), 5.0 * k, st);
            seg((2.2, 2.2), (6.5, 6.5));
        }
        Icon::Sun => {
            p.circle_stroke(c, 3.2 * k, st);
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                seg((5.3 * a.cos(), 5.3 * a.sin()), (7.3 * a.cos(), 7.3 * a.sin()));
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
            let mut pts = arc(pt(0.0, 0.0), 6.5 * k, -PI * 0.35, PI * 1.35 + 0.0, 24);
            let inner = arc(pt(3.0, -2.5), 5.2 * k, PI * 0.95, -PI * 0.15, 18);
            pts.extend(inner);
            pts.push(pts[0]);
            p.add(Shape::line(pts, st));
        }
        Icon::Gear => {
            p.circle_stroke(c, 2.4 * k, st);
            let mut pts = vec![];
            for i in 0..=64 {
                let a = i as f32 / 64.0 * TAU;
                let tooth = ((a / TAU * 16.0).floor() as i32) % 2 == 0;
                let r = if tooth { 7.0 } else { 5.4 } * k;
                pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            p.add(Shape::line(pts, st));
        }
        Icon::Help => {
            p.circle_stroke(c, 7.0 * k, st);
            p.add(Shape::line(arc(pt(0.0, -2.0), 2.4 * k, PI, TAU + PI * 0.4, 12), st));
            seg((0.8, 0.2), (0.0, 1.5));
            p.circle_filled(pt(0.0, 4.2), 0.95 * k, color);
        }
        Icon::Filter => {
            line(&[(-7.0, -5.5), (7.0, -5.5), (2.0, 0.5), (2.0, 6.5), (-2.0, 3.5), (-2.0, 0.5), (-7.0, -5.5)]);
        }
        Icon::Sort => {
            seg((-7.0, -5.0), (0.0, -5.0));
            seg((-7.0, 0.0), (-3.0, 0.0));
            seg((-7.0, 5.0), (-5.0, 5.0));
            seg((5.0, -6.0), (5.0, 6.0));
            line(&[(2.0, 3.0), (5.0, 6.0), (8.0, 3.0)]);
        }
        Icon::Bookmark => line(&[(-5.0, -6.0), (5.0, -6.0), (5.0, 6.0), (0.0, 2.0), (-5.0, 6.0), (-5.0, -6.0)]),
        Icon::GroupBy => {
            seg((-7.0, -6.0), (-4.0, -6.0));
            seg((-4.0, -6.0), (-4.0, 6.0));
            seg((-4.0, 6.0), (-7.0, 6.0));
            seg((0.0, -4.0), (7.0, -4.0));
            seg((0.0, 0.0), (7.0, 0.0));
            seg((0.0, 4.0), (7.0, 4.0));
        }
        Icon::Copy => {
            rrect(p, rect(-6.5, -6.5, 3.5, 3.5), 2.0 * k, st);
            rrect(p, rect(-3.5, -3.5, 6.5, 6.5), 2.0 * k, st);
        }
        Icon::Cut => {
            p.circle_stroke(pt(-4.0, 4.5), 2.6 * k, st);
            p.circle_stroke(pt(4.0, 4.5), 2.6 * k, st);
            line(&[(-2.6, 2.6), (2.8, -6.5)]);
            line(&[(2.6, 2.6), (-2.8, -6.5)]);
        }
        Icon::Paste => {
            rrect(p, rect(-6.0, -5.5, 6.0, 7.0), 2.0 * k, st);
            rrect(p, rect(-2.5, -7.5, 2.5, -3.5), 1.2 * k, st);
        }
        Icon::Chart => {
            seg((-6.0, 6.0), (-6.0, 0.0));
            seg((-1.0, 6.0), (-1.0, -4.0));
            seg((4.0, 6.0), (4.0, -1.0));
            seg((-7.0, 7.0), (7.0, 7.0));
        }
        Icon::ChevronDown => line(&[(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)]),
        Icon::ChevronRight => line(&[(-2.0, -4.0), (2.0, 0.0), (-2.0, 4.0)]),
        Icon::ChevronLeft => line(&[(2.0, -4.0), (-2.0, 0.0), (2.0, 4.0)]),
        Icon::Save => {
            line(&[(-6.5, -6.5), (3.5, -6.5), (6.5, -3.5), (6.5, 6.5), (-6.5, 6.5), (-6.5, -6.5)]);
            line(&[(-3.5, -6.5), (-3.5, -3.0), (2.5, -3.0), (2.5, -6.5)]);
            rrect(p, rect(-3.5, 1.0, 3.5, 6.5), 0.5, st);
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
            let a = Rect::from_center_size(pt(-3.0, 3.0), vec2(9.0 * k, 5.5 * k));
            let b = Rect::from_center_size(pt(3.0, -3.0), vec2(9.0 * k, 5.5 * k));
            // rotated capsules: approximate with rounded rects drawn as lines at 45 degrees
            let rot = |q: Pos2, ctr: Pos2| {
                let d = q - ctr;
                let (s_, c_) = (-PI / 4.0).sin_cos();
                pos2(ctr.x + d.x * c_ - d.y * s_, ctr.y + d.x * s_ + d.y * c_)
            };
            for r in [a, b] {
                let ctr = r.center();
                let rad = r.height() / 2.0;
                let mut pts = arc(pos2(r.right() - rad, ctr.y), rad, -PI / 2.0, PI / 2.0, 10);
                pts.extend(arc(pos2(r.left() + rad, ctr.y), rad, PI / 2.0, PI * 1.5, 10));
                pts.push(pts[0]);
                p.add(Shape::line(pts.into_iter().map(|q| rot(q, ctr)).collect(), st));
            }
            if icon == Icon::Unlink {
                seg((-7.0, -7.0), (7.0, 7.0));
            } else {
                seg((-1.8, 1.8), (1.8, -1.8));
            }
        }
        Icon::Indent | Icon::Outdent => {
            seg((-7.0, -6.0), (7.0, -6.0));
            seg((-1.0, -2.0), (7.0, -2.0));
            seg((-1.0, 2.0), (7.0, 2.0));
            seg((-7.0, 6.0), (7.0, 6.0));
            if icon == Icon::Indent {
                line(&[(-7.0, -2.5), (-4.0, 0.0), (-7.0, 2.5)]);
            } else {
                line(&[(-4.0, -2.5), (-7.0, 0.0), (-4.0, 2.5)]);
            }
        }
        Icon::Trash => {
            seg((-7.0, -4.5), (7.0, -4.5));
            line(&[(-2.5, -4.5), (-2.0, -7.0), (2.0, -7.0), (2.5, -4.5)]);
            line(&[(-5.5, -4.5), (-4.5, 7.0), (4.5, 7.0), (5.5, -4.5)]);
            seg((-1.5, -1.5), (-1.5, 4.0));
            seg((1.5, -1.5), (1.5, 4.0));
        }
        Icon::Check => line(&[(-6.0, 0.5), (-2.0, 4.5), (6.0, -4.5)]),
        Icon::Milestone => {
            let pts = vec![pt(0.0, -7.0), pt(7.0, 0.0), pt(0.0, 7.0), pt(-7.0, 0.0), pt(0.0, -7.0)];
            p.add(Shape::line(pts, st));
        }
        Icon::Info => {
            p.circle_stroke(c, 7.0 * k, st);
            seg((0.0, -0.5), (0.0, 4.0));
            p.circle_filled(pt(0.0, -3.5), 0.95 * k, color);
        }
        Icon::Folder => {
            line(&[(-7.0, 6.0), (-7.0, -6.0), (-2.5, -6.0), (-0.5, -4.0), (7.0, -4.0), (7.0, 6.0), (-7.0, 6.0)]);
            seg((-7.0, -1.0), (7.0, -1.0));
        }
        Icon::File => {
            line(&[(-5.5, -7.0), (2.0, -7.0), (5.5, -3.5), (5.5, 7.0), (-5.5, 7.0), (-5.5, -7.0)]);
            line(&[(2.0, -7.0), (2.0, -3.5), (5.5, -3.5)]);
        }
        Icon::Flag => {
            seg((-5.5, -7.0), (-5.5, 7.5));
            line(&[(-5.5, -6.5), (6.0, -6.5), (3.5, -3.0), (6.0, 0.5), (-5.5, 0.5)]);
        }
        Icon::Clock => {
            p.circle_stroke(c, 7.0 * k, st);
            line(&[(0.0, -4.0), (0.0, 0.0), (3.0, 2.0)]);
        }
        Icon::Alert => {
            let pts = vec![pt(0.0, -7.0), pt(7.5, 6.5), pt(-7.5, 6.5), pt(0.0, -7.0)];
            p.add(Shape::line(pts, st));
            seg((0.0, -2.5), (0.0, 1.8));
            p.circle_filled(pt(0.0, 4.2), 0.95 * k, color);
        }
        Icon::Menu => {
            for y in [-5.0, 0.0, 5.0] {
                seg((-7.0, y), (7.0, y));
            }
        }
        Icon::Sidebar => {
            rrect(p, rect(-7.0, -6.0, 7.0, 6.0), 2.0 * k, st);
            seg((-2.0, -6.0), (-2.0, 6.0));
        }
        Icon::Target => {
            p.circle_stroke(c, 7.0 * k, st);
            p.circle_stroke(c, 3.8 * k, st);
            p.circle_filled(c, 1.2 * k, color);
        }
        Icon::Layers => {
            line(&[(0.0, -7.0), (7.0, -3.5), (0.0, 0.0), (-7.0, -3.5), (0.0, -7.0)]);
            line(&[(-7.0, 0.5), (0.0, 4.0), (7.0, 0.5)]);
            line(&[(-7.0, 4.0), (0.0, 7.5), (7.0, 4.0)]);
        }
        Icon::Coins => {
            p.circle_stroke(pt(-1.5, -1.5), 5.2 * k, st);
            p.add(Shape::line(arc(pt(1.5, 1.5), 5.2 * k, -PI * 0.15, PI * 0.85, 14), st));
            seg((-1.5, -4.0), (-1.5, 1.0));
        }
        Icon::Command => {
            p.text(c, Align2::CENTER_CENTER, "⌘", FontId::proportional(13.0 * k), color);
        }
        Icon::Close => {
            seg((-5.0, -5.0), (5.0, 5.0));
            seg((5.0, -5.0), (-5.0, 5.0));
        }
        Icon::Note => {
            line(&[(-6.0, -7.0), (6.0, -7.0), (6.0, 3.0), (2.0, 7.0), (-6.0, 7.0), (-6.0, -7.0)]);
            seg((-3.0, -3.0), (3.0, -3.0));
            seg((-3.0, 0.5), (3.0, 0.5));
        }
        Icon::ZoomIn | Icon::ZoomOut => {
            p.circle_stroke(pt(-1.5, -1.5), 5.2 * k, st);
            seg((2.3, 2.3), (6.5, 6.5));
            seg((-4.0, -1.5), (1.0, -1.5));
            if icon == Icon::ZoomIn {
                seg((-1.5, -4.0), (-1.5, 1.0));
            }
        }
        Icon::Fit => {
            line(&[(-7.0, -3.0), (-7.0, -7.0), (-3.0, -7.0)]);
            line(&[(3.0, -7.0), (7.0, -7.0), (7.0, -3.0)]);
            line(&[(7.0, 3.0), (7.0, 7.0), (3.0, 7.0)]);
            line(&[(-3.0, 7.0), (-7.0, 7.0), (-7.0, 3.0)]);
        }
        Icon::Today => {
            seg((0.0, -7.0), (0.0, 7.0));
            p.circle_filled(pt(0.0, -5.0), 2.2 * k, color);
        }
        Icon::Download => {
            seg((0.0, -7.0), (0.0, 3.0));
            line(&[(-4.0, -1.0), (0.0, 3.0), (4.0, -1.0)]);
            line(&[(-7.0, 3.5), (-7.0, 7.0), (7.0, 7.0), (7.0, 3.5)]);
        }
        Icon::Chat => {
            line(&[(-7.0, -6.0), (7.0, -6.0), (7.0, 3.5), (-1.0, 3.5), (-4.5, 7.0), (-4.5, 3.5), (-7.0, 3.5), (-7.0, -6.0)]);
            for x in [-3.5, 0.0, 3.5] {
                p.circle_filled(pt(x, -1.25), 0.95 * k, color);
            }
        }
        Icon::ArrowUp => {
            seg((0.0, 6.5), (0.0, -6.0));
            line(&[(-5.0, -1.0), (0.0, -6.5), (5.0, -1.0)]);
        }
        Icon::Stop => {
            p.rect_filled(rect(-4.5, -4.5, 4.5, 4.5), 1.5 * k, color);
        }
        Icon::Sparkle => {
            let pts = vec![pt(0.0, -7.5), pt(1.8, -1.8), pt(7.5, 0.0), pt(1.8, 1.8), pt(0.0, 7.5), pt(-1.8, 1.8), pt(-7.5, 0.0), pt(-1.8, -1.8)];
            let mut closed = pts.clone();
            closed.push(pts[0]);
            p.add(Shape::line(closed, st));
        }
    }
}
