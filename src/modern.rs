//! The window chrome: green header bar, left rail, project title with view tabs,
//! pop-up menus and short notifications. Also the fonts and shared drawing helpers.

use crate::app::*;
use crate::commands::{key_label, search_glyph, shortcut_for};
use crate::model::*;
use egui::text::{LayoutJob, TextWrapping};
use egui::*;
use std::sync::Arc;

pub const HDR_GREEN: Color32 = Color32::from_rgb(50, 117, 47);
pub const HDR_GREEN_HOVER: Color32 = Color32::from_rgb(38, 96, 36);
pub const ACCENT: Color32 = Color32::from_rgb(16, 124, 16);
pub const INK: Color32 = Color32::from_rgb(50, 49, 48);
pub const INK2: Color32 = Color32::from_rgb(96, 94, 92);
pub const INK3: Color32 = Color32::from_rgb(138, 136, 134);
pub const LINE: Color32 = Color32::from_rgb(237, 235, 233);
pub const HOVER: Color32 = Color32::from_rgb(245, 245, 244);
pub const CHIP: Color32 = Color32::from_rgb(237, 236, 234);
pub const PILL_SOON: Color32 = Color32::from_rgb(252, 242, 204);
pub const PILL_LATE: Color32 = Color32::from_rgb(253, 215, 202);
pub const RAIL_SEL: Color32 = Color32::from_rgb(236, 235, 233);

pub const HEADER_BAR_H: f32 = 48.0;
pub const RAIL_W: f32 = 48.0;
pub const PAGE_H: f32 = 84.0;
pub const TOOLBAR_H: f32 = 46.0;

pub fn install_fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    f.font_data.insert("inter".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/Inter-Regular.ttf")).tweak(FontTweak { scale: 0.94, ..Default::default() })));
    f.font_data.insert("inter-sb".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")).tweak(FontTweak { scale: 0.94, ..Default::default() })));
    let rest = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut prop = vec!["inter".to_string()];
    prop.extend(rest.iter().cloned());
    f.families.insert(FontFamily::Proportional, prop);
    let mut semi = vec!["inter-sb".to_string()];
    semi.extend(rest);
    f.families.insert(FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(f);
}

/// Semibold font.
pub fn sb(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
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
    const PAL: [Color32; 10] = [
        Color32::from_rgb(227, 0, 140),
        Color32::from_rgb(218, 59, 1),
        Color32::from_rgb(64, 127, 186),
        Color32::from_rgb(214, 115, 170),
        Color32::from_rgb(21, 98, 56),
        Color32::from_rgb(135, 100, 184),
        Color32::from_rgb(3, 131, 135),
        Color32::from_rgb(202, 80, 16),
        Color32::from_rgb(0, 78, 140),
        Color32::from_rgb(152, 111, 11),
    ];
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    PAL[(h % PAL.len() as u32) as usize]
}

pub fn avatar(p: &Painter, c: Pos2, r: f32, name: &str) {
    p.circle_filled(c, r, avatar_color(name));
    p.text(c + vec2(0.0, 0.5), Align2::CENTER_CENTER, initials_of(name), sb(r * 0.78), Color32::WHITE);
}

/// Small "v" chevron.
pub fn chevron_down(p: &Painter, c: Pos2, s: f32, color: Color32) {
    p.add(Shape::line(vec![pos2(c.x - s, c.y - s * 0.5), pos2(c.x, c.y + s * 0.5), pos2(c.x + s, c.y - s * 0.5)], Stroke::new(1.3, color)));
}

pub fn chevron_right(p: &Painter, c: Pos2, s: f32, color: Color32) {
    p.add(Shape::line(vec![pos2(c.x - s * 0.5, c.y - s), pos2(c.x + s * 0.5, c.y), pos2(c.x - s * 0.5, c.y + s)], Stroke::new(1.3, color)));
}

pub fn check_mark(p: &Painter, c: Pos2, s: f32, stroke: Stroke) {
    p.add(Shape::line(vec![pos2(c.x - s, c.y), pos2(c.x - s * 0.3, c.y + s * 0.7), pos2(c.x + s, c.y - s * 0.65)], stroke));
}

fn icon_button(ui: &mut Ui, rect: Rect, id: &str, hover: Color32) -> Response {
    let r = ui.interact(rect, Id::new(id), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rect, 0.0, hover);
    }
    r
}

fn bell(p: &Painter, c: Pos2, col: Color32) {
    let st = Stroke::new(1.3, col);
    let pts = vec![
        pos2(c.x - 6.5, c.y + 4.0),
        pos2(c.x - 5.0, c.y + 2.0),
        pos2(c.x - 5.0, c.y - 2.5),
        pos2(c.x - 3.5, c.y - 6.0),
        pos2(c.x, c.y - 7.0),
        pos2(c.x + 3.5, c.y - 6.0),
        pos2(c.x + 5.0, c.y - 2.5),
        pos2(c.x + 5.0, c.y + 2.0),
        pos2(c.x + 6.5, c.y + 4.0),
        pos2(c.x - 6.5, c.y + 4.0),
    ];
    p.add(Shape::line(pts, st));
    p.add(Shape::line(vec![pos2(c.x - 2.0, c.y + 6.0), pos2(c.x, c.y + 7.5), pos2(c.x + 2.0, c.y + 6.0)], st));
}

fn gear(p: &Painter, c: Pos2, col: Color32) {
    let st = Stroke::new(1.3, col);
    p.circle_stroke(c, 3.0, st);
    let mut pts = vec![];
    for k in 0..=48 {
        let a = k as f32 / 48.0 * std::f32::consts::TAU;
        let tooth = ((a * 8.0 / std::f32::consts::TAU * 2.0).floor() as i32) % 2 == 0;
        let r = if tooth { 8.0 } else { 6.3 };
        pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
    }
    p.add(Shape::line(pts, st));
}

fn people(p: &Painter, c: Pos2, col: Color32) {
    let st = Stroke::new(1.2, col);
    p.circle_stroke(c + vec2(-2.5, -3.5), 3.0, st);
    p.add(Shape::line(
        (0..=16).map(|k| {
            let a = std::f32::consts::PI + k as f32 / 16.0 * std::f32::consts::PI;
            pos2(c.x - 2.5 + 6.0 * a.cos(), c.y + 7.0 + 6.0 * a.sin())
        }).collect(),
        st,
    ));
    p.circle_stroke(c + vec2(4.5, -1.5), 2.3, Stroke::new(1.2, col));
    p.line_segment([c + vec2(5.0, 2.5), c + vec2(9.0, 6.5)], st);
}

impl PlanApp {
    pub fn app_header(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, HDR_GREEN);
        // app launcher (3x3 dots) opens the main menu
        let lr = Rect::from_min_size(rect.min, vec2(RAIL_W, rect.height()));
        let r = icon_button(ui, lr, "launcher", HDR_GREEN_HOVER);
        for i in 0..3 {
            for j in 0..3 {
                p.circle_filled(pos2(lr.center().x - 6.0 + i as f32 * 6.0, lr.center().y - 6.0 + j as f32 * 6.0), 1.5, Color32::WHITE);
            }
        }
        if r.clicked() {
            self.toggle_menu(Menu::Launcher, pos2(rect.left() + 4.0, rect.bottom() + 2.0));
        }
        p.text(pos2(lr.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, "PlanDeck", sb(17.0), Color32::WHITE);

        // search box: opens the command palette
        let free_l = lr.right() + 120.0;
        let free_r = rect.right() - 4.0 * 52.0 - 16.0;
        let sw = (free_r - free_l).min(480.0);
        if sw > 160.0 {
            let sx = (rect.center().x - sw / 2.0).clamp(free_l, free_r - sw);
            let sr = Rect::from_min_size(pos2(sx, rect.center().y - 16.0), vec2(sw, 32.0));
            let r = ui.interact(sr, Id::new("header_search"), Sense::click());
            p.rect_filled(sr, 6.0, Color32::from_white_alpha(if r.hovered() { 56 } else { 36 }));
            search_glyph(&p, pos2(sr.left() + 18.0, sr.center().y), Color32::WHITE);
            let keys = key_label("Cmd+K");
            let kg = p.layout_no_wrap(keys, rg(13.0), Color32::from_white_alpha(200));
            let g = trunc(&p, "Search tasks and commands", rg(14.5), Color32::from_white_alpha(225), sw - 60.0 - kg.size().x);
            put(&p, pos2(sr.left() + 34.0, sr.center().y), g, Color32::from_white_alpha(225));
            p.galley(pos2(sr.right() - 12.0 - kg.size().x, sr.center().y - kg.size().y / 2.0), kg, Color32::from_white_alpha(200));
            if r.on_hover_text("Find any task or command").clicked() {
                self.actions.push(Action::CommandPalette);
            }
        }

        // right side: notifications, settings, help, user
        let mut x = rect.right();
        let av = Rect::from_min_max(pos2(x - 52.0, rect.top()), pos2(x, rect.bottom()));
        x -= 52.0;
        let ar = icon_button(ui, av, "me", HDR_GREEN_HOVER);
        let who = if self.proj.manager.trim().is_empty() { "Plan Deck".to_string() } else { self.proj.manager.clone() };
        p.circle_filled(av.center(), 15.0, Color32::from_rgb(234, 243, 232));
        p.text(av.center() + vec2(0.0, 0.5), Align2::CENTER_CENTER, initials_of(&who), sb(12.0), HDR_GREEN);
        if ar.on_hover_text("Project information").clicked() {
            self.actions.push(Action::ProjectInfo);
        }
        let help = Rect::from_min_max(pos2(x - 52.0, rect.top()), pos2(x, rect.bottom()));
        x -= 52.0;
        let hr = icon_button(ui, help, "help", HDR_GREEN_HOVER);
        p.text(help.center(), Align2::CENTER_CENTER, "?", rg(19.0), Color32::WHITE);
        if hr.on_hover_text("Help and keyboard shortcuts").clicked() {
            self.actions.push(Action::About);
        }
        let set = Rect::from_min_max(pos2(x - 52.0, rect.top()), pos2(x, rect.bottom()));
        x -= 52.0;
        let sr = icon_button(ui, set, "settings", HDR_GREEN_HOVER);
        gear(&p, set.center(), Color32::WHITE);
        if sr.on_hover_text("Settings").clicked() {
            self.toggle_menu(Menu::Settings, pos2(set.right() - 250.0, rect.bottom() + 2.0));
        }
        let nb = Rect::from_min_max(pos2(x - 52.0, rect.top()), pos2(x, rect.bottom()));
        let nr = icon_button(ui, nb, "notes", HDR_GREEN_HOVER);
        bell(&p, nb.center(), Color32::WHITE);
        let over = self.proj.resources.iter().filter(|r| r.overallocated).count();
        if over > 0 {
            p.circle_filled(nb.center() + vec2(7.0, -7.0), 3.5, Color32::from_rgb(255, 200, 60));
        }
        let msg = if over > 0 {
            let names: Vec<String> = self.proj.resources.iter().filter(|r| r.overallocated).map(|r| r.name.clone()).collect();
            format!("{} people have overlapping work: {}", over, names.join(", "))
        } else {
            "No notifications".to_string()
        };
        nr.on_hover_text(msg);
    }

    pub fn rail(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, Color32::WHITE);
        p.line_segment([rect.right_top(), rect.right_bottom()], Stroke::new(1.0, LINE));
        let item = |k: usize| Rect::from_min_size(pos2(rect.left(), rect.top() + k as f32 * 48.0), vec2(RAIL_W - 1.0, 48.0));
        // menu
        let r0 = item(0);
        let resp = icon_button(ui, r0, "rail_menu", HOVER);
        for d in [-5.0, 0.0, 5.0] {
            p.line_segment([pos2(r0.center().x - 8.0, r0.center().y + d), pos2(r0.center().x + 8.0, r0.center().y + d)], Stroke::new(1.2, INK));
        }
        if resp.on_hover_text("Menu").clicked() {
            self.toggle_menu(Menu::Launcher, pos2(rect.right() + 2.0, r0.top()));
        }
        p.line_segment([pos2(rect.left(), r0.bottom()), pos2(rect.right(), r0.bottom())], Stroke::new(1.0, LINE));
        // home: open / new
        let r1 = item(1).translate(vec2(0.0, 1.0));
        let resp = icon_button(ui, r1, "rail_home", HOVER);
        let c = r1.center();
        let st = Stroke::new(1.2, INK);
        p.add(Shape::line(
            vec![pos2(c.x - 8.0, c.y - 1.0), pos2(c.x, c.y - 8.0), pos2(c.x + 8.0, c.y - 1.0)],
            st,
        ));
        p.add(Shape::line(
            vec![pos2(c.x - 6.0, c.y - 2.5), pos2(c.x - 6.0, c.y + 7.0), pos2(c.x + 6.0, c.y + 7.0), pos2(c.x + 6.0, c.y - 2.5)],
            st,
        ));
        p.rect_stroke(Rect::from_min_max(pos2(c.x - 2.0, c.y + 2.0), pos2(c.x + 2.0, c.y + 7.0)), 0.0, st, StrokeKind::Middle);
        if resp.on_hover_text("Open a project").clicked() {
            self.actions.push(Action::Open);
        }
        // tasks of this project
        let r2 = item(2).translate(vec2(0.0, 1.0));
        let on_tasks = !matches!(self.view, View::Resources);
        if on_tasks {
            p.rect_filled(r2, 0.0, RAIL_SEL);
        }
        let resp = icon_button(ui, r2, "rail_tasks", HOVER);
        check_mark(&p, r2.center(), 7.0, Stroke::new(1.4, INK));
        if resp.on_hover_text("Tasks").clicked() {
            self.actions.push(Action::SetView(View::Grid));
        }
        let r3 = item(3).translate(vec2(0.0, 1.0));
        if self.view == View::Resources {
            p.rect_filled(r3, 0.0, RAIL_SEL);
        }
        let resp = icon_button(ui, r3, "rail_people", HOVER);
        people(&p, r3.center() + vec2(-2.0, 0.0), INK);
        if resp.on_hover_text("People").clicked() {
            self.actions.push(Action::SetView(View::Resources));
        }
    }

    pub fn date_range_text(&self) -> String {
        let s = self.proj.start_moment().date();
        let f = self.proj.finish_date().date();
        use chrono::Datelike;
        if s.year() == f.year() {
            format!("{} - {}", s.format("%b %-d"), f.format("%b %-d"))
        } else {
            format!("{} - {}", s.format("%b %-d, %Y"), f.format("%b %-d, %Y"))
        }
    }

    pub fn page_header(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, Color32::WHITE);
        let left = rect.left() + 30.0;
        let tabs_x = (rect.left() + rect.width() * 0.43).max(left + 300.0);
        let title = if self.dirty { format!("{} •", self.proj.name) } else { self.proj.name.clone() };
        let g = trunc(&p, &title, sb(22.0), INK, tabs_x - left - 40.0);
        let tr = Rect::from_min_size(pos2(left, rect.top() + 26.0), g.size());
        p.galley(tr.min, g, INK);
        let title_resp = ui.interact(tr, Id::new("title_click"), Sense::click());
        if title_resp.on_hover_text("Project information").clicked() {
            self.actions.push(Action::ProjectInfo);
        }
        p.text(pos2(left, tr.bottom() + 6.0), Align2::LEFT_TOP, self.date_range_text(), rg(14.0), INK);

        // view tabs
        let mut tabs: Vec<(Option<View>, String)> = vec![
            (Some(View::Grid), "Grid".into()),
            (Some(View::Board), "Board".into()),
            (Some(View::Gantt), "Timeline".into()),
        ];
        let extra = match self.view {
            View::Tracking => Some("Tracking"),
            View::TaskSheet => Some("Sheet"),
            View::Network => Some("Network"),
            View::Calendar => Some("Calendar"),
            View::Resources => Some("People"),
            _ => None,
        };
        if let Some(e) = extra {
            tabs.push((Some(self.view), e.into()));
        }
        tabs.push((None, "More".into()));
        let mut x = tabs_x;
        let cy = rect.top() + 38.0;
        for (v, label) in tabs {
            let g = p.layout_no_wrap(label.clone(), rg(16.0), INK);
            let w = g.size().x + if v.is_none() { 16.0 } else { 0.0 };
            let hit = Rect::from_min_max(pos2(x - 6.0, cy - 18.0), pos2(x + w + 6.0, cy + 22.0));
            let r = ui.interact(hit, Id::new(("tab", label.as_str())), Sense::click());
            let col = if r.hovered() { ACCENT } else { INK };
            p.galley(pos2(x, cy - g.size().y / 2.0), g, col);
            if v.is_none() {
                chevron_down(&p, pos2(x + w - 6.0, cy + 1.0), 4.0, col);
            }
            if v == Some(self.view) {
                p.rect_filled(Rect::from_min_max(pos2(x, cy + 15.0), pos2(x + w, cy + 18.0)), 1.0, HDR_GREEN);
            }
            if r.clicked() {
                match v {
                    Some(v) => self.actions.push(Action::SetView(v)),
                    None => self.toggle_menu(Menu::More, pos2(x - 6.0, cy + 22.0)),
                }
            }
            x += w + 28.0;
        }

        // right: team members, and zoom on the timeline
        let n = self.proj.resources.len();
        let label = format!("{} Team member{}", n, if n == 1 { "" } else { "s" });
        let g = p.layout_no_wrap(label, rg(16.0), INK);
        let gx = rect.right() - 24.0 - g.size().x;
        let mr = Rect::from_min_max(pos2(gx - 30.0, cy - 16.0), pos2(rect.right() - 16.0, cy + 16.0));
        let r = ui.interact(mr, Id::new("members"), Sense::click());
        let col = if r.hovered() { ACCENT } else { INK };
        people(&p, pos2(gx - 16.0, cy), ACCENT);
        p.galley(pos2(gx, cy - g.size().y / 2.0), g, col);
        if r.on_hover_text("Show the people on this project").clicked() {
            self.actions.push(Action::SetView(View::Resources));
        }
        if matches!(self.view, View::Gantt | View::Tracking) {
            let mut zx = mr.left() - 24.0;
            for (label, act, tip) in [("+", Action::ZoomIn, "Zoom in"), ("−", Action::ZoomOut, "Zoom out"), ("Fit", Action::ZoomEntire, "Show the whole project")] {
                let g = p.layout_no_wrap(label.into(), rg(16.0), INK);
                let w = g.size().x.max(14.0) + 16.0;
                let br = Rect::from_min_max(pos2(zx - w, cy - 15.0), pos2(zx, cy + 15.0));
                let r = ui.interact(br, Id::new(("zoom", label)), Sense::click());
                if r.hovered() {
                    p.rect_filled(br, 4.0, HOVER);
                }
                p.galley(pos2(br.center().x - g.size().x / 2.0, cy - g.size().y / 2.0), g, INK);
                if r.on_hover_text(tip).clicked() {
                    self.actions.push(act);
                }
                zx -= w + 4.0;
            }
        }
    }

    /// Buttons for the most used commands, so nobody has to hunt through menus.
    pub fn toolbar(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, Color32::WHITE);
        p.line_segment([pos2(rect.left(), rect.bottom() - 0.5), pos2(rect.right(), rect.bottom() - 0.5)], Stroke::new(1.0, LINE));
        let cy = rect.center().y - 1.0;
        type Btn = (&'static str, Action, &'static str);
        let groups: Vec<Vec<Btn>> = if self.view == View::Resources {
            vec![vec![
                ("Add person", Action::AddResource, "Add a person (resource) to the project"),
                ("Remove person", Action::DeleteResource, "Remove the selected person from the project"),
            ]]
        } else {
            let all_done = !self.sel.is_empty() && self.sel.iter().all(|&i| self.proj.tasks.get(i).map(|t| t.percent >= 100).unwrap_or(false));
            vec![
                vec![
                    ("New task", Action::InsertTask, "Insert a task above the selected one"),
                    ("Milestone", Action::InsertMilestone, "Insert a milestone (a zero-length task that marks an event)"),
                    ("Summary", Action::InsertSummary, "Group the selected tasks under a new summary task"),
                ],
                vec![
                    ("Indent", Action::Indent, "Make the selected tasks subtasks of the task above"),
                    ("Outdent", Action::Outdent, "Move the selected tasks one level up in the outline"),
                ],
                vec![
                    ("Link", Action::Link, "Link the selected tasks in order (finish-to-start). Select two or more tasks first."),
                    ("Unlink", Action::Unlink, "Remove the links of the selected tasks"),
                ],
                vec![
                    ("Details", Action::TaskInfo, "Open the task's details: dates, links, people, notes"),
                    if all_done {
                        ("Not done", Action::Percent(0), "Set the selected tasks back to 0% complete")
                    } else {
                        ("Mark complete", Action::Percent(100), "Set the selected tasks to 100% complete")
                    },
                    ("Delete", Action::Delete, "Delete the selected tasks"),
                ],
            ]
        };
        // undo / redo on the right
        let mut rx = rect.right() - 16.0;
        let mut right_min = rx;
        for (label, act, tip) in [("Redo", Action::Redo, "Redo the last undone change"), ("Undo", Action::Undo, "Undo the last change")] {
            let w = p.layout_no_wrap(label.into(), rg(14.0), INK).size().x + 22.0;
            let br = Rect::from_min_max(pos2(rx - w, cy - 15.0), pos2(rx, cy + 15.0));
            self.tool_button(ui, &p, br, label, act, tip, false);
            rx -= w + 4.0;
            right_min = br.left();
        }
        let mut x = rect.left() + 24.0;
        'outer: for (gi, g) in groups.into_iter().enumerate() {
            if gi > 0 {
                x += 8.0;
                p.line_segment([pos2(x, cy - 11.0), pos2(x, cy + 11.0)], Stroke::new(1.0, LINE));
                x += 9.0;
            }
            for (label, act, tip) in g {
                let primary = gi == 0 && matches!(act, Action::InsertTask | Action::AddResource);
                let extra = if primary { 20.0 } else { 0.0 };
                let w = p.layout_no_wrap(label.into(), if primary { sb(14.0) } else { rg(14.0) }, INK).size().x + 22.0 + extra;
                if x + w > right_min - 16.0 {
                    break 'outer;
                }
                let br = Rect::from_min_max(pos2(x, cy - 15.0), pos2(x + w, cy + 15.0));
                self.tool_button(ui, &p, br, label, act, tip, primary);
                x += w + 4.0;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tool_button(&mut self, ui: &mut Ui, p: &Painter, br: Rect, label: &str, act: Action, tip: &str, primary: bool) {
        let enabled = self.command_enabled(&act);
        let r = ui.interact(br, Id::new(("tool", label)), if enabled { Sense::click() } else { Sense::hover() });
        let hovered = r.hovered() && enabled;
        let col = if !enabled {
            Color32::from_rgb(178, 176, 174)
        } else if primary {
            Color32::WHITE
        } else {
            INK
        };
        if primary && enabled {
            p.rect_filled(br, 4.0, if hovered { HDR_GREEN_HOVER } else { HDR_GREEN });
        } else if hovered {
            p.rect_filled(br, 4.0, HOVER);
        }
        let mut tx = br.left() + 11.0;
        if primary {
            let c = pos2(tx + 6.0, br.center().y);
            p.line_segment([c - vec2(5.0, 0.0), c + vec2(5.0, 0.0)], Stroke::new(1.6, col));
            p.line_segment([c - vec2(0.0, 5.0), c + vec2(0.0, 5.0)], Stroke::new(1.6, col));
            tx += 20.0;
        }
        let g = p.layout_no_wrap(label.into(), if primary { sb(14.0) } else { rg(14.0) }, col);
        p.galley(pos2(tx, br.center().y - g.size().y / 2.0), g, col);
        let keys = shortcut_for(&act);
        let mut text = tip.to_string();
        if let Some(k) = keys {
            text = format!("{text}\n{k}");
        }
        if !enabled && !matches!(act, Action::Undo | Action::Redo) {
            text = format!("{text}\n(Select a task first.)");
        }
        if r.on_hover_text(text).clicked() && enabled {
            self.actions.push(act);
        }
    }

    pub fn toggle_menu(&mut self, m: Menu, at: Pos2) {
        if matches!(self.menu, Some((cur, _)) if cur == m) {
            self.menu = None;
        } else {
            self.menu = Some((m, at));
        }
    }

    pub fn show_menu(&mut self, ctx: &Context) {
        let Some((m, at)) = self.menu else { return };
        let mut acts: Vec<Action> = vec![];
        let mut close = false;
        let (mut crit, mut base, mut wbs, mut tl) = (self.show_critical, self.show_baseline, self.show_wbs, self.show_timeline);
        let can_undo = !self.undo.is_empty();
        let can_redo = !self.redo.is_empty();
        // columns of the Grid: (column, title, shown)
        let col_list: Vec<(crate::grid::GCol, String, bool)> =
            self.grid_movable_order().into_iter().map(|c| (c, self.gcol_title(c), !self.grid_col_hidden(c))).collect();
        let visible_cols: Vec<crate::grid::GCol> = col_list.iter().filter(|x| x.2).map(|x| x.0).collect();
        let recent: Vec<std::path::PathBuf> = self.recent_files().into_iter().filter(|p| Some(p) != self.path.as_ref()).take(5).collect();
        let mut col_toggles: Vec<(crate::grid::GCol, bool)> = vec![];
        let area = Area::new(Id::new("chrome_menu")).order(Order::Foreground).fixed_pos(at).constrain(true).show(ctx, |ui| {
            Frame::NONE
                .fill(Color32::WHITE)
                .stroke(Stroke::new(1.0, Color32::from_rgb(225, 223, 221)))
                .corner_radius(4.0)
                .shadow(epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(36) })
                .inner_margin(Margin::symmetric(0, 6))
                .show(ui, |ui| {
                    ui.set_width(250.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut item = |ui: &mut Ui, label: &str, enabled: bool, act: Action| {
                        if menu_item(ui, label, enabled, shortcut_for(&act)) {
                            acts.push(act);
                            close = true;
                        }
                    };
                    match m {
                        Menu::Launcher => {
                            item(ui, "Search tasks and commands…", true, Action::CommandPalette);
                            separator(ui);
                            heading(ui, "File");
                            item(ui, "New project", true, Action::New);
                            item(ui, "Open…", true, Action::Open);
                            for path in &recent {
                                let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                                item(ui, &format!("    {name}"), true, Action::OpenPath(path.clone()));
                            }
                            item(ui, "Save", true, Action::Save);
                            item(ui, "Save as…", true, Action::SaveAs);
                            item(ui, "Export to project XML…", true, Action::ExportXml);
                            item(ui, "Export to spreadsheet (CSV)…", true, Action::ExportCsv);
                            item(ui, "Open the sample project", true, Action::LoadSample);
                            separator(ui);
                            heading(ui, "Edit");
                            item(ui, "Undo", can_undo, Action::Undo);
                            item(ui, "Redo", can_redo, Action::Redo);
                            separator(ui);
                            heading(ui, "Project");
                            item(ui, "Project information…", true, Action::ProjectInfo);
                            item(ui, "Working time and holidays…", true, Action::WorkingTime);
                            item(ui, "Set baseline", true, Action::SetBaseline);
                            item(ui, "Clear baseline", true, Action::ClearBaseline);
                            item(ui, "Add a person", true, Action::AddResource);
                            separator(ui);
                            item(ui, "Find a task…", true, Action::FindTask);
                            item(ui, "Help and shortcuts", true, Action::About);
                        }
                        Menu::Settings => {
                            heading(ui, "Show");
                            check_item(ui, "Critical path", &mut crit);
                            check_item(ui, "Baseline bars", &mut base);
                            check_item(ui, "Outline numbers", &mut wbs);
                            check_item(ui, "Summary timeline strip", &mut tl);
                            separator(ui);
                            heading(ui, "Timeline zoom");
                            item(ui, "Zoom in", true, Action::ZoomIn);
                            item(ui, "Zoom out", true, Action::ZoomOut);
                            item(ui, "Show the whole project", true, Action::ZoomEntire);
                            separator(ui);
                            item(ui, "Expand all", true, Action::ExpandAll);
                            item(ui, "Collapse all", true, Action::CollapseAll);
                            separator(ui);
                            heading(ui, "Grid columns");
                            for (c, title, shown) in &col_list {
                                let mut on = *shown;
                                check_item(ui, title, &mut on);
                                if on != *shown {
                                    col_toggles.push((*c, on));
                                }
                            }
                            item(ui, "Reset column order", true, Action::ResetColumns);
                        }
                        Menu::Column(c) => {
                            let pos = visible_cols.iter().position(|x| *x == c).unwrap_or(0);
                            let last = visible_cols.len().saturating_sub(1);
                            item(ui, "Move left", pos > 0, Action::MoveColumn(c, pos.saturating_sub(1)));
                            item(ui, "Move right", pos < last, Action::MoveColumn(c, pos + 1));
                            item(ui, "Move to the start", pos > 0, Action::MoveColumn(c, 0));
                            item(ui, "Move to the end", pos < last, Action::MoveColumn(c, last));
                            separator(ui);
                            item(ui, "Hide this column", true, Action::ShowColumn(c, false));
                            item(ui, "Reset column order", true, Action::ResetColumns);
                            separator(ui);
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                            ui.painter().text(pos2(r.left() + 16.0, r.center().y), Align2::LEFT_CENTER, "Tip: drag a column header to move it", rg(12.5), INK3);
                        }
                        Menu::More => {
                            item(ui, "Tracking timeline", true, Action::SetView(View::Tracking));
                            item(ui, "Task sheet", true, Action::SetView(View::TaskSheet));
                            item(ui, "Calendar", true, Action::SetView(View::Calendar));
                            item(ui, "Network diagram", true, Action::SetView(View::Network));
                            item(ui, "People", true, Action::SetView(View::Resources));
                        }
                        Menu::Row(_) => {
                            item(ui, "Open details", true, Action::TaskInfo);
                            item(ui, "Show on the timeline", true, Action::ScrollToTask);
                            item(ui, "Notes…", true, Action::Notes);
                            item(ui, "Assign people…", true, Action::AssignResources);
                            separator(ui);
                            item(ui, "Mark complete", true, Action::Percent(100));
                            item(ui, "Mark in progress (50%)", true, Action::Percent(50));
                            item(ui, "Mark not started", true, Action::Percent(0));
                            separator(ui);
                            item(ui, "Insert task above", true, Action::InsertTask);
                            item(ui, "Insert milestone above", true, Action::InsertMilestone);
                            item(ui, "Insert summary task above", true, Action::InsertSummary);
                            item(ui, "Make subtask (indent)", true, Action::Indent);
                            item(ui, "Promote (outdent)", true, Action::Outdent);
                            item(ui, "Move up", true, Action::MoveUp);
                            item(ui, "Move down", true, Action::MoveDown);
                            item(ui, "Link selected tasks", true, Action::Link);
                            item(ui, "Remove links", true, Action::Unlink);
                            item(ui, "Schedule manually", true, Action::SetMode(TaskMode::Manual));
                            item(ui, "Schedule automatically", true, Action::SetMode(TaskMode::Auto));
                            separator(ui);
                            item(ui, "Delete task", true, Action::Delete);
                        }
                    }
                });
        });
        self.show_critical = crit;
        self.show_baseline = base;
        self.show_wbs = wbs;
        self.show_timeline = tl;
        for (c, on) in col_toggles {
            acts.push(Action::ShowColumn(c, on));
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

    /// Short message at the bottom of the window when something happened; offers Undo after
    /// deleting things.
    pub fn toast(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if self.status != self.toast_text || self.offer_undo {
            self.toast_text = self.status.clone();
            self.toast_at = now;
            self.toast_undo = std::mem::take(&mut self.offer_undo);
        }
        let life = if self.toast_undo { 8.0 } else { 5.0 };
        let age = now - self.toast_at;
        if self.toast_text.is_empty() || self.toast_text == "Ready" || age > life {
            return;
        }
        ctx.request_repaint();
        let alpha = if age > life - 0.5 { ((life - age) / 0.5) as f32 } else { 1.0 };
        let screen = ctx.content_rect();
        let measure = ctx.fonts_mut(|f| f.layout(self.toast_text.clone(), rg(14.0), Color32::WHITE, 560.0));
        let undo_w = if self.toast_undo { 70.0 } else { 0.0 };
        let size = measure.size() + vec2(32.0 + undo_w, 20.0);
        let r = Rect::from_center_size(pos2(screen.center().x, screen.bottom() - 40.0 - size.y / 2.0), size);
        let mut undo = false;
        let area = Area::new(Id::new("toast")).order(Order::Tooltip).fixed_pos(r.min).interactable(self.toast_undo).show(ctx, |ui| {
            let (rr, _) = ui.allocate_exact_size(size, Sense::hover());
            let p = ui.painter();
            p.rect_filled(rr, 6.0, Color32::from_rgb(50, 49, 48).gamma_multiply(alpha));
            p.galley(rr.min + vec2(16.0, 10.0), measure, Color32::WHITE.gamma_multiply(alpha));
            if self.toast_undo {
                let br = Rect::from_min_max(pos2(rr.right() - undo_w - 6.0, rr.top() + 5.0), pos2(rr.right() - 6.0, rr.bottom() - 5.0));
                let b = ui.interact(br, Id::new("toast_undo"), Sense::click());
                if b.hovered() {
                    p.rect_filled(br, 4.0, Color32::from_white_alpha(30));
                }
                p.text(br.center(), Align2::CENTER_CENTER, "Undo", sb(14.0), Color32::from_rgb(160, 220, 150).gamma_multiply(alpha));
                undo = b.clicked();
            }
        });
        if area.response.contains_pointer() {
            self.toast_at = now - 1.0; // keep it up while the pointer is on it
        }
        if undo {
            self.actions.push(Action::Undo);
            self.toast_undo = false;
            self.toast_at = now - life;
        }
    }
}

fn heading(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    ui.painter().text(pos2(r.left() + 16.0, r.center().y + 2.0), Align2::LEFT_CENTER, text, sb(13.0), INK2);
}

fn separator(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().line_segment([pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)], Stroke::new(1.0, LINE));
}

fn menu_item(ui: &mut Ui, label: &str, enabled: bool, keys: Option<String>) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    if resp.hovered() && enabled {
        ui.painter().rect_filled(r, 0.0, HOVER);
    }
    let col = if enabled { INK } else { Color32::from_rgb(190, 188, 186) };
    let kw = keys.as_ref().map(|k| ui.painter().layout_no_wrap(k.clone(), rg(12.5), INK3).size().x + 12.0).unwrap_or(0.0);
    let g = trunc(ui.painter(), label, rg(14.0), col, r.width() - 32.0 - kw);
    put(ui.painter(), pos2(r.left() + 16.0, r.center().y), g, col);
    if let Some(k) = keys {
        ui.painter().text(pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, k, rg(12.5), INK3);
    }
    enabled && resp.clicked()
}

fn check_item(ui: &mut Ui, label: &str, value: &mut bool) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 0.0, HOVER);
    }
    let b = Rect::from_center_size(pos2(r.left() + 25.0, r.center().y), vec2(16.0, 16.0));
    if *value {
        p.rect_filled(b, 2.0, ACCENT);
        check_mark(p, b.center(), 4.5, Stroke::new(1.6, Color32::WHITE));
    } else {
        p.rect_stroke(b, 2.0, Stroke::new(1.0, INK2), StrokeKind::Inside);
    }
    p.text(pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, label, rg(14.0), INK);
    if resp.clicked() {
        *value = !*value;
    }
}
