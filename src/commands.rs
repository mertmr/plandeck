//! One list of every command with its shortcut. It feeds the command palette
//! (Cmd/Ctrl+K), the shortcut hints in menus and toolbar tooltips, and the help screen.

use crate::app::*;
use crate::model::*;
use crate::modern::*;
use egui::*;

pub struct CmdDef {
    pub label: &'static str,
    pub group: &'static str,
    /// Shortcut in generic form ("Cmd+Shift+S"); shown with the platform's symbols.
    pub keys: &'static str,
    /// Other words people may search for.
    pub words: &'static str,
    pub action: Action,
}

const fn cmd(label: &'static str, group: &'static str, keys: &'static str, words: &'static str, action: Action) -> CmdDef {
    CmdDef { label, group, keys, words, action }
}

pub fn command_defs() -> Vec<CmdDef> {
    use Action as A;
    vec![
        // Task
        cmd("New task", "Task", "Insert / Cmd+I", "add insert create row", A::InsertTask),
        cmd("New milestone", "Task", "", "add insert diamond zero duration", A::InsertMilestone),
        cmd("New summary task", "Task", "", "add insert group phase parent", A::InsertSummary),
        cmd("Task details…", "Task", "Shift+F2", "information info open edit properties dialog", A::TaskInfo),
        cmd("Notes…", "Task", "", "comment memo description", A::Notes),
        cmd("Assign people…", "Task", "", "resources assign team member", A::AssignResources),
        cmd("Indent (make subtask)", "Task", "Tab / Alt+Shift+Right", "demote child subtask outline", A::Indent),
        cmd("Outdent (promote)", "Task", "Shift+Tab / Alt+Shift+Left", "promote parent outline", A::Outdent),
        cmd("Move task up", "Task", "Alt+Shift+Up", "reorder", A::MoveUp),
        cmd("Move task down", "Task", "Alt+Shift+Down", "reorder", A::MoveDown),
        cmd("Link selected tasks", "Task", "Cmd+L / Cmd+F2", "dependency predecessor connect finish start", A::Link),
        cmd("Unlink tasks", "Task", "Cmd+Shift+F2", "remove dependency predecessor disconnect", A::Unlink),
        cmd("Mark 100% complete", "Task", "", "done finish progress check", A::Percent(100)),
        cmd("Mark 75% complete", "Task", "", "progress", A::Percent(75)),
        cmd("Mark 50% complete", "Task", "", "progress in progress half", A::Percent(50)),
        cmd("Mark 25% complete", "Task", "", "progress", A::Percent(25)),
        cmd("Mark 0% complete", "Task", "", "progress not started reset", A::Percent(0)),
        cmd("Schedule manually", "Task", "", "manual pin mode", A::SetMode(TaskMode::Manual)),
        cmd("Schedule automatically", "Task", "", "auto mode", A::SetMode(TaskMode::Auto)),
        cmd("Scroll to task", "Task", "Ctrl+Shift+F5", "show bar timeline gantt go", A::ScrollToTask),
        cmd("Delete", "Task", "Delete", "remove erase", A::Delete),
        // Edit
        cmd("Undo", "Edit", "Cmd+Z", "back revert", A::Undo),
        cmd("Redo", "Edit", "Cmd+Shift+Z / Cmd+Y", "again", A::Redo),
        cmd("Select all tasks", "Edit", "Cmd+A", "everything", A::SelectAll),
        cmd("Find a task…", "Edit", "Cmd+F", "search go to jump", A::FindTask),
        cmd("Search commands…", "Edit", "Cmd+K", "palette command actions", A::CommandPalette),
        // View
        cmd("Grid", "View", "Cmd+1", "list table tasks", A::SetView(View::Grid)),
        cmd("Board", "View", "Cmd+2", "kanban cards", A::SetView(View::Board)),
        cmd("Timeline (Gantt chart)", "View", "Cmd+3", "gantt bars chart", A::SetView(View::Gantt)),
        cmd("Tracking Gantt", "View", "Cmd+4", "baseline progress", A::SetView(View::Tracking)),
        cmd("Task sheet", "View", "Cmd+5", "table spreadsheet columns", A::SetView(View::TaskSheet)),
        cmd("Calendar", "View", "Cmd+6", "month", A::SetView(View::Calendar)),
        cmd("Network diagram", "View", "Cmd+7", "pert boxes", A::SetView(View::Network)),
        cmd("People (resource sheet)", "View", "Cmd+8", "resources team members", A::SetView(View::Resources)),
        cmd("Zoom in", "View", "Cmd+=", "timescale bigger", A::ZoomIn),
        cmd("Zoom out", "View", "Cmd+-", "timescale smaller", A::ZoomOut),
        cmd("Show the whole project", "View", "", "zoom entire fit", A::ZoomEntire),
        cmd("Expand all", "View", "", "outline open show subtasks", A::ExpandAll),
        cmd("Collapse all", "View", "", "outline close hide subtasks", A::CollapseAll),
        cmd("Critical path", "View", "", "highlight red late slack", A::Toggle(Opt::Critical)),
        cmd("Baseline bars", "View", "", "plan compare", A::Toggle(Opt::Baseline)),
        cmd("Outline numbers", "View", "", "wbs numbering", A::Toggle(Opt::Wbs)),
        cmd("Summary timeline strip", "View", "", "overview", A::Toggle(Opt::Timeline)),
        cmd("Reset column order", "View", "", "columns default layout", A::ResetColumns),
        // Project
        cmd("Project information…", "Project", "", "name manager start date currency statistics", A::ProjectInfo),
        cmd("Working time and holidays…", "Project", "", "calendar days off vacation", A::WorkingTime),
        cmd("Set baseline", "Project", "", "save plan snapshot", A::SetBaseline),
        cmd("Clear baseline", "Project", "", "remove plan snapshot", A::ClearBaseline),
        cmd("Add a person", "Project", "", "resource team member new", A::AddResource),
        cmd("Remove the selected person", "Project", "", "delete resource", A::DeleteResource),
        // File
        cmd("New project", "File", "Cmd+N", "blank create", A::New),
        cmd("Open…", "File", "Cmd+O", "file load mpp xml", A::Open),
        cmd("Save", "File", "Cmd+S", "write", A::Save),
        cmd("Save as…", "File", "Cmd+Shift+S", "copy mpp xml write", A::SaveAs),
        cmd("Export to Project XML…", "File", "", "mspdi microsoft", A::ExportXml),
        cmd("Export to spreadsheet (CSV)…", "File", "", "excel csv", A::ExportCsv),
        cmd("Open the sample project", "File", "", "example demo", A::LoadSample),
        cmd("Help and keyboard shortcuts", "Help", "F1", "keys about", A::About),
    ]
}

/// Shortcut text with the platform's symbols ("⌘⇧S" on a Mac, "Ctrl+Shift+S" elsewhere).
pub fn key_label(keys: &str) -> String {
    let mac = cfg!(target_os = "macos");
    keys.split(" / ")
        .map(|k| {
            if mac {
                let mut s = k.to_string();
                for (a, b) in [("Cmd+", "⌘"), ("Ctrl+", "⌃"), ("Shift+", "⇧"), ("Alt+", "⌥")] {
                    s = s.replace(a, b);
                }
                for (a, b) in [("Right", "→"), ("Left", "←"), ("Up", "↑"), ("Down", "↓")] {
                    if s.ends_with(a) && s.len() > a.len() {
                        s = format!("{}{}", &s[..s.len() - a.len()], b);
                    }
                }
                s
            } else {
                k.replace("Cmd+", "Ctrl+")
            }
        })
        .collect::<Vec<_>>()
        .join("  ")
}

/// The first shortcut of an action, ready to show.
pub fn shortcut_for(a: &Action) -> Option<String> {
    command_defs().into_iter().find(|c| &c.action == a && !c.keys.is_empty()).map(|c| key_label(c.keys.split(" / ").next().unwrap_or("")))
}

/// How well `query` matches `hay`; None when some word of the query is missing.
pub fn fuzzy(hay: &str, query: &str) -> Option<i32> {
    let h = hay.to_lowercase();
    let mut total = 0;
    for w in query.to_lowercase().split_whitespace() {
        if let Some(p) = h.find(w) {
            let boundary = p == 0 || h[..p].chars().last().map(|c| !c.is_alphanumeric()).unwrap_or(true);
            total += 100 - (p as i32).min(60) + if boundary { 60 } else { 0 };
        } else {
            // letters in order ("lnk" finds "link")
            let mut it = h.chars();
            if !w.chars().all(|c| it.any(|x| x == c)) {
                return None;
            }
            total += 10;
        }
    }
    Some(total)
}

#[derive(Default)]
pub struct Palette {
    pub query: String,
    pub sel: usize,
    /// Opened with Cmd+F: tasks come first.
    pub find: bool,
    pub focused: bool,
    pub scroll_to_sel: bool,
}

#[derive(Clone)]
enum Item {
    Cmd { label: String, group: &'static str, keys: String, enabled: bool, on: Option<bool>, action: Action },
    Task(usize),
}

impl PlanApp {
    pub fn open_palette(&mut self, find: bool) {
        self.menu = None;
        self.edit = None;
        self.palette = Some(Palette { find, ..Default::default() });
    }

    /// Whether a command can run now (greyed out in menus and the palette otherwise).
    pub fn command_enabled(&self, a: &Action) -> bool {
        let has_sel = !self.sel.is_empty();
        match a {
            Action::Undo => !self.undo.is_empty(),
            Action::Redo => !self.redo.is_empty(),
            Action::Link => self.sel.len() >= 2,
            Action::Indent
            | Action::Outdent
            | Action::Unlink
            | Action::Percent(_)
            | Action::SetMode(_)
            | Action::TaskInfo
            | Action::Notes
            | Action::AssignResources
            | Action::ScrollToTask
            | Action::MoveUp
            | Action::MoveDown => has_sel,
            Action::Delete => has_sel || (self.view == View::Resources && self.res_sel.is_some()),
            Action::DeleteResource => self.res_sel.is_some(),
            Action::SelectAll => !self.proj.tasks.is_empty(),
            _ => true,
        }
    }

    pub fn opt_on(&self, o: Opt) -> bool {
        match o {
            Opt::Critical => self.show_critical,
            Opt::Baseline => self.show_baseline,
            Opt::Wbs => self.show_wbs,
            Opt::Timeline => self.show_timeline,
        }
    }

    fn palette_items(&self, query: &str, find: bool) -> Vec<Item> {
        let q = query.trim();
        let mut cmds: Vec<(i32, usize, Item)> = vec![];
        if !find || !q.is_empty() {
            for (k, c) in command_defs().into_iter().enumerate() {
                let hay = format!("{} {} {}", c.label, c.group, c.words);
                let Some(mut s) = fuzzy(&hay, q) else { continue };
                if let Some(ls) = fuzzy(c.label, q) {
                    s += ls; // matches in the label count most
                }
                let on = if let Action::Toggle(o) = c.action { Some(self.opt_on(o)) } else { None };
                let label = match on {
                    Some(true) => format!("Hide: {}", c.label.to_lowercase()),
                    Some(false) => format!("Show: {}", c.label.to_lowercase()),
                    None => c.label.to_string(),
                };
                let enabled = self.command_enabled(&c.action);
                cmds.push((s, k, Item::Cmd { label, group: c.group, keys: key_label(c.keys), enabled, on, action: c.action }));
            }
            for (k, p) in self.prefs.recent.iter().enumerate() {
                let path = std::path::PathBuf::from(p);
                let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                if q.is_empty() || self.path.as_ref() == Some(&path) {
                    continue;
                }
                if let Some(s) = fuzzy(&format!("open recent {name}"), q) {
                    cmds.push((s, 1000 + k, Item::Cmd { label: format!("Open recent: {name}"), group: "File", keys: String::new(), enabled: true, on: None, action: Action::OpenPath(path) }));
                }
            }
        }
        if !q.is_empty() {
            cmds.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        }
        let mut tasks: Vec<(i32, usize)> = vec![];
        if find || !q.is_empty() {
            let id: Option<usize> = q.trim_start_matches('#').parse().ok();
            for (i, t) in self.proj.tasks.iter().enumerate() {
                if id == Some(i + 1) {
                    tasks.push((10_000, i));
                } else if let Some(s) = fuzzy(&t.name, q) {
                    tasks.push((s, i));
                }
            }
            if !q.is_empty() {
                tasks.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            }
            tasks.truncate(200);
        }
        let cmds = cmds.into_iter().map(|c| c.2);
        let tasks = tasks.into_iter().map(|t| Item::Task(t.1));
        if find {
            tasks.chain(cmds).collect()
        } else {
            cmds.chain(tasks).collect()
        }
    }

    /// The command palette: type to find any command or task; Enter runs it.
    pub fn show_palette(&mut self, ctx: &Context) {
        let Some(mut pal) = self.palette.take() else { return };
        let (up, down, enter, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let toggle = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K));
        if esc || toggle {
            return;
        }
        let items = self.palette_items(&pal.query, pal.find);
        if down && !items.is_empty() {
            pal.sel = (pal.sel + 1) % items.len();
            pal.scroll_to_sel = true;
        }
        if up && !items.is_empty() {
            pal.sel = (pal.sel + items.len() - 1) % items.len();
            pal.scroll_to_sel = true;
        }
        pal.sel = pal.sel.min(items.len().saturating_sub(1));
        let mut run: Option<Item> = if enter { items.get(pal.sel).cloned() } else { None };
        let screen = ctx.content_rect();
        let width = (screen.width() - 32.0).min(620.0);
        let id = Id::new("palette");
        let parents = self.parent_chain_names();
        let modal = Modal::new(id)
            .area(Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, 70.0)))
            .backdrop_color(Color32::from_black_alpha(60))
            .frame(
                Frame::NONE
                    .fill(Color32::WHITE)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, Color32::from_rgb(225, 223, 221)))
                    .shadow(epaint::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(50) }),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                // search field
                let (fr, _) = ui.allocate_exact_size(vec2(width, 52.0), Sense::hover());
                let p = ui.painter().clone();
                search_glyph(&p, pos2(fr.left() + 24.0, fr.center().y), INK2);
                let hint = if pal.find { "Find a task by name or ID…" } else { "Type a command or a task name…" };
                let te = TextEdit::singleline(&mut pal.query).id(Id::new("palette_text")).frame(Frame::NONE).font(rg(17.0)).hint_text(hint).desired_width(width - 60.0);
                // a child Ui so the field doesn't move the layout cursor of the list below
                let inner = Rect::from_min_max(pos2(fr.left() + 44.0, fr.top() + 14.0), pos2(fr.right() - 12.0, fr.bottom() - 12.0));
                let r = ui.new_child(UiBuilder::new().max_rect(inner)).add(te);
                if !pal.focused || !r.has_focus() {
                    r.request_focus();
                    pal.focused = true;
                }
                if r.changed() {
                    pal.sel = 0;
                    pal.scroll_to_sel = true;
                }
                p.line_segment([pos2(fr.left(), fr.bottom()), pos2(fr.right(), fr.bottom())], Stroke::new(1.0, LINE));
                if items.is_empty() {
                    let (er, _) = ui.allocate_exact_size(vec2(width, 60.0), Sense::hover());
                    ui.painter().text(er.center(), Align2::CENTER_CENTER, "Nothing matches. Try other words.", rg(14.0), INK2);
                    return;
                }
                ScrollArea::vertical().max_height((screen.height() - 220.0).clamp(160.0, 460.0)).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add_space(4.0);
                    let mut last_kind: Option<bool> = None;
                    for (k, it) in items.iter().enumerate() {
                        let is_task = matches!(it, Item::Task(_));
                        if last_kind != Some(is_task) {
                            let title = if is_task { "Tasks" } else if pal.query.trim().is_empty() { "All commands" } else { "Commands" };
                            let (hr, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
                            ui.painter().text(pos2(hr.left() + 18.0, hr.center().y + 2.0), Align2::LEFT_CENTER, title, sb(12.0), INK3);
                            last_kind = Some(is_task);
                        }
                        let (rr, resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
                        let selected = k == pal.sel;
                        if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                            pal.sel = k;
                        }
                        let p = ui.painter();
                        if selected {
                            p.rect_filled(rr.shrink2(vec2(6.0, 1.0)), 5.0, Color32::from_rgb(234, 243, 232));
                            if pal.scroll_to_sel {
                                resp.scroll_to_me(None);
                            }
                        }
                        let cy = rr.center().y;
                        match it {
                            Item::Cmd { label, group, keys, enabled, on, .. } => {
                                let col = if *enabled { INK } else { Color32::from_rgb(170, 168, 166) };
                                let mut x = rr.left() + 18.0;
                                if let Some(on) = on {
                                    let b = Rect::from_center_size(pos2(x + 7.0, cy), vec2(14.0, 14.0));
                                    if *on {
                                        p.rect_filled(b, 2.0, ACCENT);
                                        check_mark(p, b.center(), 4.0, Stroke::new(1.5, Color32::WHITE));
                                    } else {
                                        p.rect_stroke(b, 2.0, Stroke::new(1.0, INK2), StrokeKind::Inside);
                                    }
                                    x += 22.0;
                                }
                                let right_w = if keys.is_empty() { 0.0 } else { p.layout_no_wrap(keys.clone(), rg(13.0), INK2).size().x + 16.0 };
                                let g = trunc(p, label, rg(15.0), col, rr.width() - (x - rr.left()) - right_w - 90.0);
                                let w = put(p, pos2(x, cy), g, col);
                                let gtxt = if *enabled { group.to_string() } else { format!("{group} · select a task first") };
                                let g2 = trunc(p, &gtxt, rg(12.5), INK3, rr.right() - right_w - (x + w + 12.0) - 18.0);
                                put(p, pos2(x + w + 12.0, cy + 0.5), g2, INK3);
                                if !keys.is_empty() {
                                    p.text(pos2(rr.right() - 18.0, cy), Align2::RIGHT_CENTER, keys, rg(13.0), INK2);
                                }
                            }
                            Item::Task(i) => {
                                let t = &self.proj.tasks[*i];
                                let idg = p.layout_no_wrap(format!("{}", i + 1), rg(13.0), INK3);
                                p.galley(pos2(rr.left() + 18.0, cy - idg.size().y / 2.0), idg, INK3);
                                let font = if t.summary { sb(15.0) } else { rg(15.0) };
                                let right = format!("{} – {}", t.start.format("%b %-d"), t.finish.format("%b %-d"));
                                let rw = p.layout_no_wrap(right.clone(), rg(13.0), INK2).size().x;
                                let x = rr.left() + 58.0;
                                let g = trunc(p, &t.name, font, INK, rr.width() - 58.0 - rw - 60.0);
                                let w = put(p, pos2(x, cy), g, INK);
                                if let Some(par) = parents.get(*i).and_then(|x| x.as_ref()) {
                                    let g2 = trunc(p, par, rg(12.5), INK3, rr.right() - rw - 40.0 - (x + w + 12.0));
                                    put(p, pos2(x + w + 12.0, cy + 0.5), g2, INK3);
                                }
                                p.text(pos2(rr.right() - 18.0, cy), Align2::RIGHT_CENTER, right, rg(13.0), INK2);
                            }
                        }
                        if resp.clicked() {
                            run = Some(it.clone());
                        }
                    }
                    ui.add_space(4.0);
                });
                // footer
                let (ft, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
                let p = ui.painter();
                p.line_segment([ft.left_top(), ft.right_top()], Stroke::new(1.0, LINE));
                p.text(pos2(ft.left() + 18.0, ft.center().y), Align2::LEFT_CENTER, "↑↓ to choose   ↵ to run   esc to close", rg(12.0), INK3);
            });
        pal.scroll_to_sel = false;
        if modal.should_close() && run.is_none() {
            return;
        }
        match run {
            Some(Item::Cmd { enabled: false, .. }) => {
                self.status = "Select a task first, then run this command.".into();
                self.palette = Some(pal);
            }
            Some(Item::Cmd { action, .. }) => self.actions.push(action),
            Some(Item::Task(i)) => self.actions.push(Action::GoToTask(i)),
            None => self.palette = Some(pal),
        }
    }

    /// For every task, "Parent › Grandparent" path text (empty for top-level tasks).
    fn parent_chain_names(&self) -> Vec<Option<String>> {
        let mut stack: Vec<(u32, String)> = vec![];
        let mut out = vec![];
        for t in &self.proj.tasks {
            while stack.last().map(|(l, _)| *l >= t.level).unwrap_or(false) {
                stack.pop();
            }
            out.push(if stack.is_empty() { None } else { Some(stack.iter().map(|s| s.1.as_str()).collect::<Vec<_>>().join(" › ")) });
            stack.push((t.level, t.name.clone()));
        }
        out
    }

    /// Select a task, open its collapsed parents and scroll it into view.
    pub fn go_to_task(&mut self, i: usize) {
        if i >= self.proj.tasks.len() {
            return;
        }
        let parents = self.proj.parents();
        let mut j = parents[i];
        while let Some(k) = j {
            self.proj.tasks[k].collapsed = false;
            j = parents[k];
        }
        if matches!(self.view, View::Resources) {
            self.view = View::Grid;
        }
        self.sel = vec![i];
        self.anchor = Some(i);
        self.pending_scroll_to = Some(i);
        if matches!(self.view, View::Gantt | View::Tracking) {
            let t = &self.proj.tasks[i];
            let x = ((t.start - self.origin()).num_minutes() as f32 / 1440.0) * self.ppd();
            if x < self.scroll_x || x > self.scroll_x + self.gantt_w - 80.0 {
                self.scroll_x = (x - 40.0).max(0.0);
            }
        }
        if self.view == View::Calendar {
            self.cal_month = self.proj.tasks[i].start.date();
        }
    }
}

/// Magnifying glass.
pub fn search_glyph(p: &Painter, c: Pos2, col: Color32) {
    p.circle_stroke(c + vec2(-1.5, -1.5), 5.5, Stroke::new(1.5, col));
    p.line_segment([c + vec2(2.6, 2.6), c + vec2(7.0, 7.0)], Stroke::new(1.8, col));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_matches_words_and_letters() {
        assert!(fuzzy("Link selected tasks", "link").is_some());
        assert!(fuzzy("Link selected tasks", "lnk").is_some());
        assert!(fuzzy("Link selected tasks", "tasks link").is_some());
        assert!(fuzzy("Link selected tasks", "zebra").is_none());
        assert_eq!(fuzzy("anything", ""), Some(0));
        // a match at a word start beats one inside a word
        assert!(fuzzy("Indent task", "ind").unwrap() > fuzzy("Find it", "ind").unwrap());
    }

    #[test]
    fn every_action_listed_once_and_shortcuts_render() {
        let defs = command_defs();
        for (i, a) in defs.iter().enumerate() {
            assert!(!defs[i + 1..].iter().any(|b| b.action == a.action), "duplicate: {}", a.label);
        }
        assert!(shortcut_for(&Action::Save).is_some());
        assert!(shortcut_for(&Action::ExportCsv).is_none());
        let s = key_label("Cmd+Shift+S");
        assert!(s == "⌘⇧S" || s == "Ctrl+Shift+S", "{s}");
        let s = key_label("Alt+Shift+Right");
        assert!(s == "⌥⇧→" || s == "Alt+Shift+Right", "{s}");
    }
}
