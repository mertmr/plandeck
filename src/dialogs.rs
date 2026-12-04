//! Dialog windows: Task Information, Project Information, Change Working Time, messages.

use crate::app::*;
use crate::model::*;
use chrono::NaiveDate;
use egui::*;

pub enum Dialog {
    TaskInfo(TaskInfoState),
    ProjectInfo(ProjectInfoState),
    WorkingTime(WorkingTimeState),
    Message { title: String, text: String },
    ConfirmDiscard { then: Action },
    About,
}

#[derive(Clone)]
pub struct PredRow {
    pub id: String,
    pub kind: LinkType,
    pub lag: String,
}

pub struct TaskInfoState {
    pub idx: usize,
    pub uid: u32,
    pub tab: usize,
    pub name: String,
    pub dur: String,
    pub start: String,
    pub finish: String,
    pub pct: u8,
    pub manual: bool,
    pub milestone: bool,
    pub summary: bool,
    pub constraint_on: bool,
    pub constraint: String,
    pub preds: Vec<PredRow>,
    pub res: Vec<(u32, String, bool)>,
    pub notes: String,
    pub error: String,
}

impl TaskInfoState {
    pub fn from_task(p: &Project, i: usize) -> TaskInfoState {
        let t = &p.tasks[i];
        TaskInfoState {
            idx: i,
            uid: t.uid,
            tab: 0,
            name: t.name.clone(),
            dur: fmt_duration(t.duration),
            start: fmt_date_short(t.start.date()),
            finish: fmt_date_short(t.finish.date()),
            pct: t.percent,
            manual: t.mode == TaskMode::Manual,
            milestone: t.is_milestone(),
            summary: t.summary,
            constraint_on: t.constraint.is_some(),
            constraint: t.constraint.map(|c| fmt_date_short(c.date())).unwrap_or_default(),
            preds: t
                .preds
                .iter()
                .filter_map(|l| {
                    let idx = p.index_of_uid(l.pred)?;
                    Some(PredRow { id: (idx + 1).to_string(), kind: l.kind, lag: fmt_lag(l.lag).trim_start_matches('+').to_string() })
                })
                .collect(),
            res: p.resources.iter().map(|r| (r.uid, r.name.clone(), t.resources.contains(&r.uid))).collect(),
            notes: t.notes.clone(),
            error: String::new(),
        }
    }
}

pub struct ProjectInfoState {
    pub name: String,
    pub manager: String,
    pub start: String,
    pub currency: String,
    pub error: String,
}

impl ProjectInfoState {
    pub fn from(p: &Project) -> ProjectInfoState {
        ProjectInfoState {
            name: p.name.clone(),
            manager: p.manager.clone(),
            start: fmt_date_short(p.start),
            currency: p.currency.clone(),
            error: String::new(),
        }
    }
}

pub struct WorkingTimeState {
    pub holidays: Vec<NaiveDate>,
    pub new_date: String,
    pub error: String,
}

impl WorkingTimeState {
    pub fn from(p: &Project) -> WorkingTimeState {
        let mut h = p.holidays.clone();
        h.sort();
        WorkingTimeState { holidays: h, new_date: String::new(), error: String::new() }
    }
}

/// Keys shown on the help screen, written the macOS way; `modern::keys` shows them as Ctrl+… on Windows and Linux.
const SHORTCUTS: &[(&str, &str)] = &[
    ("⌘K", "Command palette: find any command or task"),
    ("⌘F", "Search the task list"),
    ("⌘1 … ⌘8", "Switch views (Grid … People)"),
    ("⌘\\", "Show or hide the sidebar"),
    ("Type on a row", "Rename the selected task"),
    ("Enter / F2", "Edit the selected task's name"),
    ("Tab / ⇧Tab", "Indent / outdent (also ⌥⇧→ / ⌥⇧←)"),
    ("⌥⇧↑ / ⌥⇧↓", "Move the task up / down"),
    ("Insert / ⌘I", "Insert a task"),
    ("⌘L / ⌘F2", "Link the selected tasks"),
    ("⇧⌘F2", "Remove links"),
    ("⇧F2 / double-click", "Task details"),
    ("Delete", "Delete the selected tasks"),
    ("⌘A", "Select all tasks"),
    ("Esc", "Clear the selection"),
    ("⌃⇧F5", "Scroll to the selected task"),
    ("⌘Z / ⇧⌘Z", "Undo / redo"),
    ("⌘+ / ⌘−", "Zoom the timescale"),
    ("⌘S / ⇧⌘S", "Save / save as"),
    ("⌘N / ⌘O", "New / open"),
    ("F1", "This help"),
];

fn field(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([110.0, 20.0], Label::new(RichText::new(label).color(th().ink)));
        add(ui);
    });
}

fn title(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).font(crate::modern::display(20.0)).color(th().ink));
    ui.add_space(8.0);
}

/// The main button of a dialog.
fn primary(ui: &mut Ui, label: &str) -> bool {
    let b = Button::new(RichText::new(label).font(crate::modern::md(14.0)).color(th().on_accent)).fill(th().accent).stroke(Stroke::NONE).min_size(vec2(88.0, 34.0));
    ui.add(b).clicked()
}

/// A secondary dialog button.
fn secondary(ui: &mut Ui, label: &str) -> bool {
    let b = Button::new(RichText::new(label).font(crate::modern::md(14.0))).fill(th().surface).stroke(Stroke::new(1.0, th().line_strong)).min_size(vec2(88.0, 34.0));
    ui.add(b).clicked()
}

impl PlanApp {
    pub fn show_dialogs(&mut self, ctx: &Context) {
        let Some(mut d) = self.dialog.take() else { return };
        let mut keep = true;
        match &mut d {
            Dialog::Message { title: t, text } => {
                let r = Modal::new(Id::new("msg")).show(ctx, |ui| {
                    ui.set_max_width(420.0);
                    title(ui, t);
                    ui.label(text.as_str());
                    ui.add_space(8.0);
                    ui.horizontal(|ui| primary(ui, "OK")).inner
                });
                if r.inner || r.should_close() {
                    keep = false;
                }
            }
            Dialog::About => {
                let r = Modal::new(Id::new("about")).show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    title(ui, "PlanDeck – project scheduling");
                    ui.label(RichText::new(format!("Version {}", crate::update::CURRENT)).color(th().ink3));
                    ui.label("Plan tasks, link them, assign people and follow progress on a Gantt chart.");
                    ui.add_space(6.0);
                    ui.label(RichText::new("Files").strong());
                    ui.label("• Opens Microsoft Project .mpp files (Project 2000 to current) and Project XML files.");
                    ui.label("• Reads tasks, outline, dates, durations, % complete, links, resources, assignments, notes, custom fields and the project calendar's holidays.");
                    ui.label("• Saves as .plandeck, and exports Project XML (opens in Microsoft Project and others) or CSV.");
                    ui.add_space(6.0);
                    ui.label(RichText::new("Getting around").strong());
                    ui.label(crate::modern::keys("• Press ⌘K to find any command or task by typing; ⌘F searches the task list."));
                    ui.label("• Select a row and just start typing to rename it; Enter edits, Tab moves to the next cell.");
                    ui.label("• Click the circle in front of a task to mark it complete. Right-click a task for more.");
                    ui.add_space(6.0);
                    ui.label(RichText::new("Keyboard shortcuts").strong());
                    ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for (k, v) in SHORTCUTS {
                            ui.horizontal(|ui| {
                                ui.add_sized([150.0, 18.0], Label::new(RichText::new(crate::modern::keys(k)).monospace().size(11.5)));
                                ui.label(*v);
                            });
                        }
                    });
                    ui.add_space(8.0);
                    primary(ui, "Close")
                });
                if r.inner || r.should_close() {
                    keep = false;
                }
            }
            Dialog::ConfirmDiscard { then } => {
                let name = self.display_name();
                let mut choice = 0;
                let r = Modal::new(Id::new("confirm")).show(ctx, |ui| {
                    ui.set_max_width(400.0);
                    title(ui, "Save changes?");
                    ui.label(format!("Do you want to save the changes you made to '{name}'?"));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if primary(ui, "Save") {
                            choice = 1;
                        }
                        if secondary(ui, "Don't save") {
                            choice = 2;
                        }
                        if secondary(ui, "Cancel") {
                            choice = 3;
                        }
                    });
                });
                if r.should_close() {
                    choice = 3;
                }
                let then = then.clone();
                match choice {
                    1 => {
                        keep = false;
                        if self.save() {
                            self.dirty = false;
                            self.run_unguarded(then);
                        }
                    }
                    2 => {
                        keep = false;
                        self.dirty = false;
                        self.run_unguarded(then);
                    }
                    3 => keep = false,
                    _ => {}
                }
            }
            Dialog::ProjectInfo(st) => {
                let mut ok = false;
                let mut cancel = false;
                let (s, f) = (self.proj.start_moment(), self.proj.finish_date());
                let roll = self.proj.rollup_cost_work();
                let (cost, work): (f64, f64) = self
                    .proj
                    .tasks
                    .iter()
                    .zip(roll.iter())
                    .filter(|(t, _)| !t.summary)
                    .fold((0.0, 0.0), |a, (_, r)| (a.0 + r.0, a.1 + r.1));
                let leaves: Vec<&Task> = self.proj.tasks.iter().filter(|t| !t.summary).collect();
                let total: f64 = leaves.iter().map(|t| t.duration.max(1) as f64).sum();
                let done: f64 = leaves.iter().map(|t| t.duration.max(1) as f64 * t.percent as f64 / 100.0).sum();
                let pct = if total > 0.0 { done / total * 100.0 } else { 0.0 };
                let cal = self.proj.calendar();
                let days = (cal.to_w(f) - cal.to_w(s)) as f64 / DAY_MIN as f64;
                let r = Modal::new(Id::new("projinfo")).show(ctx, |ui| {
                    ui.set_width(460.0);
                    title(ui, "Project Information");
                    field(ui, "Name", |ui| {
                        ui.add(TextEdit::singleline(&mut st.name).desired_width(300.0));
                    });
                    field(ui, "Manager", |ui| {
                        ui.add(TextEdit::singleline(&mut st.manager).desired_width(300.0));
                    });
                    field(ui, "Start date", |ui| {
                        ui.add(TextEdit::singleline(&mut st.start).desired_width(160.0));
                        ui.label(RichText::new("e.g. 2026-12-07").color(th().ink2).size(11.0));
                    });
                    field(ui, "Currency", |ui| {
                        ui.add(TextEdit::singleline(&mut st.currency).desired_width(60.0));
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.label(RichText::new("Statistics").strong());
                    Grid::new("stats").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                        ui.label("Start");
                        ui.label(fmt_date(s));
                        ui.end_row();
                        ui.label("Finish");
                        ui.label(fmt_date(f));
                        ui.end_row();
                        ui.label("Duration");
                        ui.label(format!("{} days", fmt_num((days * 10.0).round() / 10.0)));
                        ui.end_row();
                        ui.label("Work");
                        ui.label(format!("{} hrs", fmt_num(work.round())));
                        ui.end_row();
                        ui.label("Cost");
                        ui.label(money(cost, &st.currency));
                        ui.end_row();
                        ui.label("Complete");
                        ui.label(format!("{:.0}%", pct));
                        ui.end_row();
                        ui.label("Tasks / Resources");
                        ui.label(format!("{} / {}", self.proj.tasks.len(), self.proj.resources.len()));
                        ui.end_row();
                    });
                    if !st.error.is_empty() {
                        ui.colored_label(th().danger, &st.error);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ok = primary(ui, "OK");
                        cancel = secondary(ui, "Cancel");
                    });
                });
                if cancel || r.should_close() {
                    keep = false;
                } else if ok {
                    match parse_date(&st.start) {
                        Some(mut date) => {
                            while is_weekend(date) {
                                date = date.succ_opt().unwrap();
                            }
                            self.checkpoint();
                            self.proj.name = st.name.trim().to_string();
                            self.proj.manager = st.manager.trim().to_string();
                            self.proj.currency = st.currency.trim().to_string();
                            self.proj.start = date;
                            self.changed();
                            keep = false;
                        }
                        None => st.error = "The start date isn't a date I can read.".into(),
                    }
                }
            }
            Dialog::WorkingTime(st) => {
                let mut ok = false;
                let mut cancel = false;
                let r = Modal::new(Id::new("worktime")).show(ctx, |ui| {
                    ui.set_width(420.0);
                    title(ui, "Change Working Time");
                    ui.label("Working days are Monday to Friday, 8:00–12:00 and 13:00–17:00 (8 hours a day).");
                    ui.label("Add holidays and other days off below; tasks skip them.");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(&mut st.new_date).hint_text("2026-12-25").desired_width(140.0));
                        if ui.button("+  Add day off").clicked() {
                            match parse_date(&st.new_date) {
                                Some(d) => {
                                    if !st.holidays.contains(&d) {
                                        st.holidays.push(d);
                                        st.holidays.sort();
                                    }
                                    st.new_date.clear();
                                    st.error.clear();
                                }
                                None => st.error = "That isn't a date I can read.".into(),
                            }
                        }
                    });
                    if !st.error.is_empty() {
                        ui.colored_label(th().danger, &st.error);
                    }
                    ui.add_space(4.0);
                    ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        let mut remove = None;
                        if st.holidays.is_empty() {
                            ui.label(RichText::new("No days off yet.").color(th().ink2));
                        }
                        for (k, h) in st.holidays.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(fmt_date_short(*h));
                                if is_weekend(*h) {
                                    ui.label(RichText::new("(weekend)").color(th().ink2));
                                }
                                if ui.small_button("×").on_hover_text("Remove").clicked() {
                                    remove = Some(k);
                                }
                            });
                        }
                        if let Some(k) = remove {
                            st.holidays.remove(k);
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ok = primary(ui, "OK");
                        cancel = secondary(ui, "Cancel");
                    });
                });
                if cancel || r.should_close() {
                    keep = false;
                } else if ok {
                    self.checkpoint();
                    self.proj.holidays = st.holidays.clone();
                    self.changed();
                    keep = false;
                }
            }
            Dialog::TaskInfo(st) => {
                let mut ok = false;
                let mut cancel = false;
                let n = self.proj.tasks.len();
                let ids: Vec<(usize, String)> = (0..n).filter(|&i| i != st.idx).map(|i| (i + 1, self.proj.tasks[i].name.clone())).collect();
                let r = Modal::new(Id::new("taskinfo")).show(ctx, |ui| {
                    ui.set_width(560.0);
                    title(ui, "Task Information");
                    ui.horizontal(|ui| {
                        for (k, t) in ["General", "Predecessors", "Resources", "Advanced", "Notes"].iter().enumerate() {
                            if ui.selectable_label(st.tab == k, *t).clicked() {
                                st.tab = k;
                            }
                        }
                    });
                    ui.separator();
                    field(ui, "Name", |ui| {
                        ui.add(TextEdit::singleline(&mut st.name).desired_width(400.0));
                    });
                    ui.add_space(4.0);
                    ui.allocate_ui(vec2(540.0, 250.0), |ui| {
                        ui.set_min_height(250.0);
                        ui.vertical(|ui| match st.tab {
                            0 => {
                                if st.summary {
                                    ui.label(RichText::new("This is a summary task: its dates and duration come from its subtasks.").color(th().ink2));
                                }
                                ui.add_enabled_ui(!st.summary, |ui| {
                                    field(ui, "Duration", |ui| {
                                        ui.add(TextEdit::singleline(&mut st.dur).desired_width(120.0));
                                        ui.label(RichText::new("e.g. 3d, 2w, 4h").color(th().ink2).size(11.0));
                                    });
                                    field(ui, "Start", |ui| {
                                        ui.add(TextEdit::singleline(&mut st.start).desired_width(160.0));
                                    });
                                    field(ui, "Finish", |ui| {
                                        ui.add(TextEdit::singleline(&mut st.finish).desired_width(160.0));
                                    });
                                    field(ui, "% Complete", |ui| {
                                        ui.add(Slider::new(&mut st.pct, 0..=100).suffix("%"));
                                    });
                                    field(ui, "Schedule mode", |ui| {
                                        ui.radio_value(&mut st.manual, false, "Auto Scheduled");
                                        ui.radio_value(&mut st.manual, true, "Manually Scheduled");
                                    });
                                    field(ui, "", |ui| {
                                        ui.checkbox(&mut st.milestone, "Mark task as milestone (zero duration)");
                                    });
                                });
                            }
                            1 => {
                                ui.label(RichText::new("Tasks that must happen before this one").color(th().ink2));
                                Grid::new("preds").num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
                                    ui.strong("ID");
                                    ui.strong("Task Name");
                                    ui.strong("Type");
                                    ui.strong("Lag");
                                    ui.end_row();
                                    let mut remove = None;
                                    for (k, row) in st.preds.iter_mut().enumerate() {
                                        ui.add(TextEdit::singleline(&mut row.id).desired_width(40.0));
                                        let name = row.id.trim().parse::<usize>().ok().and_then(|id| ids.iter().find(|x| x.0 == id)).map(|x| x.1.clone()).unwrap_or_else(|| "—".into());
                                        ui.add_sized([200.0, 18.0], Label::new(name).truncate());
                                        ComboBox::from_id_salt(("ptype", k)).selected_text(row.kind.long_label()).width(170.0).show_ui(ui, |ui| {
                                            for lt in LinkType::ALL {
                                                ui.selectable_value(&mut row.kind, lt, lt.long_label());
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.add(TextEdit::singleline(&mut row.lag).desired_width(60.0).hint_text("0d"));
                                            if ui.small_button("×").clicked() {
                                                remove = Some(k);
                                            }
                                        });
                                        ui.end_row();
                                    }
                                    if let Some(k) = remove {
                                        st.preds.remove(k);
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Add:");
                                    ComboBox::from_id_salt("addpred").selected_text("choose a task…").width(300.0).show_ui(ui, |ui| {
                                        for (id, name) in &ids {
                                            if ui.selectable_label(false, format!("{id}  {name}")).clicked() {
                                                st.preds.push(PredRow { id: id.to_string(), kind: LinkType::FS, lag: String::new() });
                                            }
                                        }
                                    });
                                });
                            }
                            2 => {
                                if st.res.is_empty() {
                                    ui.label(RichText::new("There are no resources yet. Add them in the Resource Sheet, or type names in the Resource Names column.").color(th().ink2));
                                }
                                ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
                                    for (_, name, on) in st.res.iter_mut() {
                                        ui.checkbox(on, name.as_str());
                                    }
                                });
                            }
                            3 => {
                                ui.checkbox(&mut st.constraint_on, "Start no earlier than");
                                ui.add_enabled_ui(st.constraint_on, |ui| {
                                    field(ui, "Date", |ui| {
                                        ui.add(TextEdit::singleline(&mut st.constraint).desired_width(160.0));
                                    });
                                });
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("Auto-scheduled tasks start as soon as their predecessors allow. A 'start no earlier than' date holds a task back until that day.")
                                        .color(th().ink2),
                                );
                                ui.label(RichText::new(format!("Unique ID: {}", st.uid)).color(th().ink2));
                            }
                            _ => {
                                ui.add(TextEdit::multiline(&mut st.notes).desired_width(530.0).desired_rows(11));
                            }
                        });
                    });
                    if !st.error.is_empty() {
                        ui.colored_label(th().danger, &st.error);
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ok = primary(ui, "OK");
                        cancel = secondary(ui, "Cancel");
                    });
                });
                if cancel || r.should_close() {
                    keep = false;
                } else if ok {
                    match self.apply_task_info(st) {
                        Ok(()) => keep = false,
                        Err(e) => st.error = e,
                    }
                }
            }
        }
        if keep && self.dialog.is_none() {
            self.dialog = Some(d);
        }
    }

    fn apply_task_info(&mut self, st: &TaskInfoState) -> Result<(), String> {
        let i = self.proj.index_of_uid(st.uid).ok_or("The task no longer exists.")?;
        let mut copy = self.proj.clone();
        let cal = copy.calendar();
        let pred_text = st
            .preds
            .iter()
            .filter(|r| !r.id.trim().is_empty())
            .map(|r| {
                let lag = r.lag.trim();
                let lag = if lag.is_empty() || lag == "0" { String::new() } else if lag.starts_with('-') || lag.starts_with('+') { lag.to_string() } else { format!("+{lag}") };
                format!("{}{}{}", r.id.trim(), r.kind.label(), lag)
            })
            .collect::<Vec<_>>()
            .join(",");
        let preds = copy.parse_preds(i, &pred_text)?;
        let t = &mut copy.tasks[i];
        t.name = st.name.trim().to_string();
        t.notes = st.notes.clone();
        t.preds = preds;
        t.resources = st.res.iter().filter(|r| r.2).map(|r| r.0).collect();
        if !t.summary {
            let mut dur = parse_duration(&st.dur).ok_or("The duration isn't valid (try 3d, 2w or 4h).")?;
            if st.milestone {
                dur = 0;
            } else if dur == 0 && t.milestone {
                dur = DAY_MIN;
            }
            t.milestone = st.milestone;
            t.percent = st.pct;
            let new_mode = if st.manual { TaskMode::Manual } else { TaskMode::Auto };
            let start = parse_date(&st.start).ok_or("The start date isn't valid.")?;
            let start_changed = start != t.start.date();
            let finish = parse_date(&st.finish).ok_or("The finish date isn't valid.")?;
            let dur_changed = dur != t.duration;
            if !dur_changed && finish != t.finish.date() && !st.milestone {
                let s_w = cal.to_w(if start_changed { start.and_hms_opt(8, 0, 0).unwrap() } else { t.start });
                let f_w = cal.to_w(finish.and_hms_opt(17, 0, 0).unwrap());
                if f_w < s_w {
                    return Err("The finish can't be before the start.".into());
                }
                dur = f_w - s_w;
            }
            t.duration = dur;
            if new_mode == TaskMode::Manual {
                t.manual_start = Some(if start_changed || t.mode != TaskMode::Manual { start.and_hms_opt(8, 0, 0).unwrap() } else { t.manual_start.unwrap_or(t.start) });
            }
            t.mode = new_mode;
            if st.constraint_on {
                let c = parse_date(&st.constraint).ok_or("The 'start no earlier than' date isn't valid.")?;
                t.constraint = Some(c.and_hms_opt(8, 0, 0).unwrap());
            } else {
                t.constraint = None;
            }
            if start_changed && new_mode == TaskMode::Auto {
                t.constraint = Some(start.and_hms_opt(8, 0, 0).unwrap());
            }
        }
        self.checkpoint();
        self.proj = copy;
        self.changed();
        Ok(())
    }
}
