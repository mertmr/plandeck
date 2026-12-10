//! Application state, file handling and actions.

use crate::dialogs::Dialog;
use crate::model::*;
use chrono::{Duration, NaiveDate};
use egui::*;
use std::path::PathBuf;
pub use crate::theme::{deepen, mix, phase, th};

pub const ROW_H: f32 = 30.0;
pub const HEADER_H: f32 = 44.0;
pub const ON_WEB: bool = cfg!(target_arch = "wasm32");
#[cfg(target_arch = "wasm32")]
pub const PLAN_FILES: &str = ".mpp,.mpt,.mpx,.xml,.csv,.tsv,.plandeck";
pub const SAVE_FORMATS: [(&str, &str); 5] = [
    ("Microsoft Project file (.mpp)", "mpp"),
    ("PlanDeck project", crate::files::NATIVE_EXT),
    ("Project XML (opens in desktop project apps)", "xml"),
    ("Microsoft Project template (.mpt)", "mpt"),
    ("MPX (Project 98 and earlier)", "mpx"),
];
pub const ZOOMS: [f32; 8] = [1.5, 3.0, 6.0, 10.0, 16.0, 24.0, 36.0, 56.0];

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum View { Grid, Board, Gantt, Tracking, TaskSheet, Resources, Workload, Network, Calendar, Assistant }

#[derive(Clone, Copy, PartialEq, Debug, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Col { Id, Info, Mode, Wbs, Name, Duration, Start, Finish, Pred, Res, Pct, Work, Cost, Slack, BStart, BFinish, Custom(u8) }

impl Col {
    fn spec(self) -> (&'static str, f32) {
        match self {
            Col::Id => ("", 36.0), Col::Info => ("i", 26.0), Col::Mode => ("Mode", 56.0), Col::Wbs => ("WBS", 46.0),
            Col::Name => ("Task Name", 200.0), Col::Duration => ("Duration", 72.0), Col::Start => ("Start", 132.0),
            Col::Finish => ("Finish", 132.0), Col::Pred => ("Predecessors", 92.0), Col::Res => ("Resource Names", 150.0),
            Col::Pct => ("% Complete", 80.0), Col::Work => ("Work", 70.0), Col::Cost => ("Cost", 90.0),
            Col::Slack => ("Total Slack", 80.0), Col::BStart => ("Baseline Start", 132.0), Col::BFinish => ("Baseline Finish", 132.0),
            Col::Custom(_) => ("Custom", 130.0),
        }
    }
    pub fn title(self) -> &'static str { self.spec().0 }
    pub fn width(self) -> f32 { self.spec().1 }
    pub fn movable(self) -> bool { !matches!(self, Col::Id | Col::Info) }
    pub fn editable(self) -> bool { matches!(self, Col::Name | Col::Duration | Col::Start | Col::Finish | Col::Pred | Col::Res | Col::Pct | Col::Custom(_)) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Export { Xml, Csv, Ics }

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    New, Open, OpenPath(PathBuf), Save, SaveAs, ExportXml, ExportCsv, ExportIcs, ShareLink,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    OpenSharedLink(String),
    Undo, Redo, Copy, Cut, Paste, Duplicate, InsertTask, InsertMilestone, InsertSummary, Delete,
    Indent, Outdent, Link, Unlink, Percent(u8), SetMode(TaskMode), TaskInfo, Notes, ScrollToTask,
    SetView(View), ZoomIn, ZoomOut, ZoomEntire, ProjectInfo, WorkingTime, SetBaseline, ClearBaseline,
    AddResource, DeleteResource, ExpandAll, CollapseAll, MoveUp, MoveDown, About, GetDesktop, Quit,
    LoadSample, AssignResources, MoveColumn(crate::grid::GCol, usize), ShowColumn(crate::grid::GCol, bool),
    AutoFitColumn(crate::grid::GCol), AutoFitColumns, ResetColumns,
    SortGrid(crate::grid::GCol, bool, bool), RemoveGridSort(crate::grid::GCol), ReverseGridSort(crate::grid::GCol),
    ClearGridSort, ClearGridFilters, ResetGridView, SaveGridView, ApplyGridView(usize), DeleteGridView(usize),
    ToggleCritical, ToggleBaseline, ToggleSummaryCards, ToggleDoneTasks, ToggleTimelineStrip, ToggleSidebar,
    SetTheme(crate::theme::ThemeMode), SetAutoSave(u32), ToggleAutoSave, CommandPalette, OpenMenu(Menu),
    SelectAll, FocusSearch, GoToToday, RevealTask(usize), LoadTemplate(&'static str), StartBlank,
    RestoreRecovery, DiscardRecovery, ToggleSimple, SetScale(f32), SetZoom(usize), LinkPair(u32, u32),
    MarkDone(usize), ShowTips, RevealTaskInfo(usize), ShowAttention, CheckForUpdates, InstallUpdate,
    RestartToUpdate, SkipUpdate, DismissUpdate, OpenUpdatePage, ToggleAutoUpdate, ShowForecast, Rescue,
    ShowHistory, CompareFile, MergeFile, StatusReport,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DragKind { Move, Resize, Link }
#[derive(Clone, Debug)]
pub struct BarDrag { pub row: usize, pub kind: DragKind, pub origin: Pos2, pub cur: Pos2 }
#[derive(Clone, Debug)]
pub struct CellEdit { pub row: usize, pub col: Col, pub text: String, pub focused: bool, pub resource: bool, pub rcol: u8 }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Menu { Launcher, Settings, Row(usize), Column(crate::grid::GCol), Columns, Filter, Sort, Group, Views, Attention, BoardPeople }

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum BoardPeople { #[default] Everyone, Person(u32), Nobody }

#[derive(Clone, Copy, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum GridGroup { #[default] None, Phase, Person, Status }
impl GridGroup { pub fn label(self) -> &'static str { ["None", "Phase", "Person", "Status"][self as usize] } }

#[derive(Clone, Copy, PartialEq, Debug, Eq, serde::Serialize, serde::Deserialize)]
pub enum TaskProgress { NotStarted, InProgress, Done }
impl TaskProgress { pub fn label(self) -> &'static str { ["Not started", "In progress", "Done"][self as usize] } }

#[derive(Clone, Copy, PartialEq, Debug, Eq, serde::Serialize, serde::Deserialize)]
pub enum DueRange { Overdue, Today, Week, Month }
impl DueRange { pub fn label(self) -> &'static str { ["Overdue", "Due today", "Due this week", "Due in 30 days"][self as usize] } }

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum PersonPick { Nobody, Person(String) }
impl PersonPick {
    pub fn label(&self) -> String { match self { Self::Nobody => "No one assigned".into(), Self::Person(n) => n.clone() } }
}

#[derive(Clone, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct GridFilter {
    #[serde(default)] pub status: Option<TaskProgress>,
    #[serde(default)] pub due: Option<DueRange>,
    #[serde(default)] pub person: Option<PersonPick>,
    #[serde(default)] pub critical: bool,
    #[serde(default)] pub milestone: bool,
    #[serde(default)] pub notes: bool,
}
impl GridFilter { pub fn is_empty(&self) -> bool { *self == Self::default() } }

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct GridSort { pub col: String, #[serde(default)] pub desc: bool }

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct SavedView {
    pub name: String,
    #[serde(default)] pub filter: String,
    #[serde(default)] pub grid_filter: GridFilter,
    #[serde(default)] pub sort: Vec<GridSort>,
    #[serde(default)] pub group: GridGroup,
}

fn yes() -> bool { true }
fn one() -> f32 { 1.0 }

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    #[serde(default)] pub grid_order: Vec<String>,
    #[serde(default)] pub grid_hidden: Vec<String>,
    #[serde(default)] pub grid_widths: std::collections::HashMap<String, f32>,
    #[serde(default)] pub table_order: Vec<Col>,
    #[serde(default)] pub recent: Vec<String>,
    #[serde(default)] pub theme: crate::theme::ThemeMode,
    #[serde(default)] pub sidebar_collapsed: bool,
    #[serde(default)] pub hide_summary: bool,
    #[serde(default)] pub hide_done: bool,
    #[serde(default)] pub grid_sort: Vec<GridSort>,
    #[serde(default)] pub grid_group: GridGroup,
    #[serde(default)] pub saved_views: Vec<SavedView>,
    #[serde(default = "yes")] pub autosave: bool,
    #[serde(default)] pub autosave_seconds: u32,
    #[serde(default = "yes")] pub simple: bool,
    #[serde(default = "one")] pub ui_scale: f32,
    #[serde(default)] pub tips_done: bool,
    #[serde(default)] pub desktop_offered: bool,
    #[serde(default)] pub manual_updates: bool,
    #[serde(default)] pub skip_version: String,
    #[serde(default)] pub ai_model: String,
    #[serde(default)] pub ai_effort: String,
}

impl Default for Prefs {
    fn default() -> Self { serde_json::from_str("{}").unwrap() }
}

impl Prefs {
    pub fn autosaves(&self) -> bool { self.autosave && !ON_WEB }
    pub fn autosave_every(&self) -> u32 { if self.autosave_seconds == 0 { 1 } else { self.autosave_seconds } }
    pub fn autosave_when(&self) -> String {
        match self.autosave_every() { s if s < 60 => "after every change".into(), s => format!("every {} minutes", s / 60) }
    }
}

pub fn prefs_path() -> Option<PathBuf> {
    if cfg!(target_arch = "wasm32") { return Some(PathBuf::from("/plandeck-data/settings.json")); }
    let base = if cfg!(target_os = "windows") { std::env::var_os("APPDATA").map(PathBuf::from) }
        else if cfg!(target_os = "macos") { std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support")) }
        else { std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))) }?;
    Some(base.join("PlanDeck/settings.json"))
}

pub struct Screenshot { pub path: PathBuf, pub frames: u32, pub requested: bool }

pub struct PlanApp {
    pub proj: Project, pub path: Option<PathBuf>, pub dirty: bool,
    pub undo: Vec<Project>, pub redo: Vec<Project>, pub view: View,
    pub sel: Vec<usize>, pub anchor: Option<usize>, pub task_clip: Option<TaskClip>,
    pub res_sel: Option<usize>, pub edit: Option<CellEdit>, pub zoom: usize,
    pub table_w: f32, pub scroll_y: f32, pub scroll_x: f32, pub res_scroll_y: f32,
    pub work_scroll_x: f32, pub work_scroll_y: f32, pub work_today_scroll: f32,
    pub show_timeline: bool, pub show_critical: bool, pub show_wbs: bool, pub show_baseline: bool,
    pub col_w: std::collections::HashMap<Col, f32>, pub dialog: Option<Dialog>, pub actions: Vec<Action>,
    pub status: String, pub drag: Option<BarDrag>, pub shot: Option<Screenshot>, pub last_title: String,
    pub net_offset: Vec2, pub cal_month: NaiveDate, pub pending_scroll_to: Option<usize>, pub gantt_w: f32,
    pub allow_close: bool, pub today: NaiveDate, pub today_at: f64, pub menu: Option<(Menu, Pos2)>,
    pub grid_scroll_y: f32, pub grid_scroll_x: f32, pub board_scroll: f32, pub board_scroll_x: f32,
    pub compact: bool, pub drawer_open: bool, pub toolbar_need: f32, pub welcome_scroll: f32,
    pub touch_area: Rect, pub touch: crate::touch::TouchScroll, pub board_drag: Option<usize>,
    pub board_people: BoardPeople, pub col_drag: Option<crate::grid::GCol>,
    pub mpp_base: Option<(PathBuf, Project)>, pub mpp_base_print: Option<u64>, pub prefs: Prefs,
    pub table_order: Vec<Col>, pub table_col_drag: Option<Col>,
    pub toast_text: String, pub toast_at: f64, pub toast_undo: bool, pub offer_undo: bool,
    pub filter: String, pub grid_filter: GridFilter, pub grid_groups_closed: std::collections::HashSet<String>,
    pub focus_search: bool, pub palette: Option<crate::modern::Palette>, pub dark_applied: Option<bool>,
    pub dirty_since: Option<f64>, pub welcome_hidden: bool, pub confetti: Option<crate::easy::Confetti>,
    pub tip_step: usize, pub anchors: std::collections::HashMap<&'static str, Rect>,
    pub recovery_name: Option<String>, pub recovery_pending: Option<PathBuf>, pub recovery_slot: Option<PathBuf>,
    pub recovery_at: f64, pub bug_at: Option<f64>,
    #[cfg(test)] pub bug_next_frame: bool,
    pub updater: crate::update::Updater,
    pub assistant: crate::assistant::Assistant,
}

impl PlanApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>, shot: Option<PathBuf>) -> Self {
        let ctx = &cc.egui_ctx;
        #[cfg(target_arch = "wasm32")] crate::storage::init(ctx);
        crate::modern::install_fonts(ctx);
        #[cfg(target_os = "macos")] crate::macos_open::set_context(ctx);
        crate::theme::apply(ctx, false);
        let today = chrono::Local::now().date_naive();
        let demo = (shot.is_some() && std::env::var_os("PLANDECK_WELCOME").is_none()) || std::env::var_os("PLANDECK_DIALOG").is_some();
        let proj = if demo { Project::sample(today) } else { let mut p = Project::new_blank(today); p.schedule(); p };
        let prefs: Prefs = prefs_path().and_then(|p| crate::storage::read(&p).ok()).and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        let mut app = Self {
            proj, path: None, dirty: false, undo: vec![], redo: vec![], view: View::Grid,
            sel: if demo { vec![6] } else { vec![] }, anchor: None, task_clip: None, res_sel: None, edit: None,
            zoom: 5, table_w: 760.0, scroll_y: 0.0, scroll_x: 0.0, res_scroll_y: 0.0, work_scroll_x: 0.0, work_scroll_y: 0.0, work_today_scroll: 0.0,
            show_timeline: false, show_critical: false, show_wbs: false, show_baseline: false, col_w: Default::default(),
            dialog: None, actions: vec![], status: "Ready".into(), drag: None,
            shot: shot.map(|p| Screenshot { path: p, frames: 0, requested: false }), last_title: String::new(),
            net_offset: vec2(20.0, 20.0), cal_month: today, pending_scroll_to: None, gantt_w: 800.0, allow_close: false,
            today, today_at: 0.0, menu: None, grid_scroll_y: 0.0, grid_scroll_x: 0.0, board_scroll: 0.0, board_scroll_x: 0.0,
            compact: false, drawer_open: false, toolbar_need: 0.0, welcome_scroll: 0.0, touch_area: Rect::NOTHING,
            touch: Default::default(), board_drag: None, board_people: BoardPeople::Everyone, col_drag: None,
            mpp_base: None, mpp_base_print: None, table_order: prefs.table_order.clone(), prefs, table_col_drag: None,
            toast_text: "Ready".into(), toast_at: 0.0, toast_undo: false, offer_undo: false, filter: String::new(),
            grid_filter: GridFilter::default(), grid_groups_closed: Default::default(), focus_search: false, palette: None,
            dark_applied: None, dirty_since: None, welcome_hidden: false, confetti: None, tip_step: 0, anchors: Default::default(),
            recovery_name: None, recovery_pending: None, recovery_slot: None, recovery_at: 0.0, bug_at: None,
            #[cfg(test)] bug_next_frame: false,
            updater: crate::update::Updater::inert(ctx), assistant: Default::default(),
        };
        if app.shot.is_none() { app.updater = crate::update::Updater::start(ctx, !app.prefs.manual_updates, app.prefs.skip_version.clone()); }
        if let Ok(v) = std::env::var("PLANDECK_SIMPLE") { app.prefs.simple = v != "0"; }
        if !demo { app.find_recovery(); }
        app.apply_column_prefs();
        app.reset_view_for_project();
        if let Some(p) = open {
            match p.to_str().filter(|s| crate::share::is_share_link(s)) { Some(link) => app.open_shared(link), None => app.open_path(p) }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(h) = crate::storage::page_hash().filter(|h| crate::share::is_share_link(h)) { app.open_shared(&h); }
        if ON_WEB && !app.prefs.desktop_offered && app.shot.is_none() && app.dialog.is_none() && app.proj.tasks.is_empty() && crate::storage::desktop_os().is_some() {
            app.prefs.desktop_offered = true; app.save_prefs(); app.dialog = Some(Dialog::GetDesktop);
        }
        if let Ok(v) = std::env::var("PLANDECK_VIEW") {
            app.view = match v.as_str() {
                "tracking" => View::Tracking, "sheet" => View::TaskSheet, "resources" => View::Resources,
                "workload" => View::Workload, "network" => View::Network, "calendar" => View::Calendar,
                "project" | "gantt" | "timeline" => View::Gantt, "board" => View::Board, "assistant" => View::Assistant,
                _ => View::Grid,
            };
            if app.view == View::Tracking { app.show_critical = true; }
        }
        if let Ok(v) = std::env::var("PLANDECK_DIALOG") {
            let parts: Vec<&str> = v.split(':').collect();
            match parts[0] {
                "task" if !app.proj.tasks.is_empty() => {
                    let row = parts.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0).min(app.proj.tasks.len() - 1);
                    let mut st = crate::dialogs::TaskInfoState::from_task(&app.proj, row);
                    st.tab = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
                    app.dialog = Some(Dialog::TaskInfo(st));
                }
                "worktime" => app.dialog = Some(Dialog::WorkingTime(crate::dialogs::WorkingTimeState::from(&app.proj))),
                "projinfo" => app.dialog = Some(Dialog::ProjectInfo(crate::dialogs::ProjectInfoState::from(&app.proj))),
                "about" => app.dialog = Some(Dialog::About),
                "desktop" => app.dialog = Some(Dialog::GetDesktop),
                "confirm" => app.dialog = Some(Dialog::ConfirmDiscard { then: Action::New, why: None }),
                "forecast" => app.open_forecast(ctx),
                "rescue" => app.open_rescue(ctx),
                "report" => app.open_report(),
                "share" => app.share_link(),
                "history" => app.open_history(),
                "compare" => app.compare_with(PathBuf::from(parts[1..].join(":"))),
                "merge" => app.open_merge(Some(PathBuf::from(parts[1..].join(":")))),
                "message" => app.dialog = Some(Dialog::Message { title: "Couldn't open the file".into(), text: "The file isn't a Microsoft Project file I can read. It may be damaged or from a newer version.".into() }),
                _ => {}
            }
        }
        app
    }

    pub fn apply_column_prefs(&mut self) {
        if self.proj.grid_order.is_empty() && self.proj.grid_hidden.is_empty() {
            (self.proj.grid_order, self.proj.grid_hidden) = (self.prefs.grid_order.clone(), self.prefs.grid_hidden.clone());
        }
    }

    pub fn remember_recent(&mut self, path: &std::path::Path) {
        if cfg!(target_arch = "wasm32") { return; }
        let p = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().to_string();
        self.prefs.recent.retain(|x| *x != p);
        self.prefs.recent.insert(0, p);
        self.prefs.recent.truncate(8);
        self.save_prefs();
    }

    pub fn recent_files(&self) -> Vec<PathBuf> { self.prefs.recent.iter().map(PathBuf::from).filter(|p| p.exists()).collect() }
    pub fn notify_undoable(&mut self, msg: String) { self.status = msg; self.offer_undo = true; }

    pub fn save_prefs(&self) {
        if self.shot.is_some() { return; }
        if let Some(p) = prefs_path() {
            if let Some(dir) = p.parent() { crate::storage::create_dir_all(dir); }
            if let Ok(t) = serde_json::to_string_pretty(&self.prefs) { let _ = crate::storage::write_replacing(&p, t.as_bytes()); }
        }
    }

    pub fn set_autosave(&mut self, on: bool) {
        if on && self.path.is_none() && !self.save_as() {
            self.status = "Auto save needs the project saved to a file first".into();
            return;
        }
        self.prefs.autosave = on;
        self.save_prefs();
        self.status = if on { format!("Auto save is on – saving {}", self.prefs.autosave_when()) } else { "Auto save is off".into() };
    }

    pub fn ppd(&self) -> f32 { ZOOMS[self.zoom.min(ZOOMS.len() - 1)] }

    pub fn origin(&self) -> chrono::NaiveDateTime {
        let first = self.proj.tasks.iter().map(|t| t.baseline.map_or(t.start, |b| b.0.min(t.start)).date()).min();
        (first.map_or(self.proj.start, |d| d.min(self.proj.start)).min(self.today) - Duration::days(21)).and_hms_opt(0, 0, 0).unwrap()
    }

    pub fn reset_view_for_project(&mut self) {
        self.scroll_y = 0.0;
        self.scroll_x = ((self.proj.start.and_hms_opt(0, 0, 0).unwrap() - self.origin()).num_minutes() as f32 / 1440.0 * self.ppd() - 24.0).max(0.0);
        (self.cal_month, self.net_offset, self.edit, self.res_sel) = (self.proj.start, vec2(20.0, 20.0), None, None);
        self.task_list_replaced();
        self.board_people = BoardPeople::Everyone;
        self.grid_groups_closed.clear();
        self.grid_scroll_y = 0.0;
        if self.sel.iter().any(|&i| i >= self.proj.tasks.len()) { self.sel.clear(); }
        self.dialog = None;
        self.assistant_plan_replaced();
    }

    pub fn checkpoint(&mut self) {
        self.undo.push(self.proj.clone());
        if self.undo.len() > 100 { self.undo.remove(0); }
        self.redo.clear();
    }
    pub fn task_list_replaced(&mut self) { self.drag = None; self.board_drag = None; }

    pub fn changed(&mut self) {
        self.proj.normalize_levels();
        self.proj.schedule();
        self.dirty = true;
        self.sel.retain(|&i| i < self.proj.tasks.len());
        if self.proj.cycle_warning { self.status = "Warning: some links form a loop; dates may be wrong.".into(); }
    }

    pub fn task_matches(&self, i: usize) -> bool { crate::grid::task_matches_text(&self.proj, i, &self.filter) }
    pub fn phase_colors(&self) -> Vec<Color32> { crate::grid::phase_colors_for(&self.proj) }
    pub fn filtering(&self) -> bool { !self.filter.trim().is_empty() }
    pub fn board_people(&self) -> BoardPeople {
        match self.board_people { BoardPeople::Person(u) if !self.proj.resources.iter().any(|r| r.uid == u) => BoardPeople::Everyone, f => f }
    }
    pub fn board_person_matches(&self, i: usize) -> bool {
        let t = &self.proj.tasks[i];
        match self.board_people() { BoardPeople::Everyone => true, BoardPeople::Person(u) => t.has_resource(u), BoardPeople::Nobody => t.assignments.is_empty() }
    }
    pub fn done_hidden(&self, i: usize) -> bool { self.prefs.hide_done && self.proj.tasks[i].percent >= 100 }
    pub fn hidden_done_count(&self) -> usize { if !self.prefs.hide_done { 0 } else { self.proj.tasks.iter().filter(|t| !t.summary && t.percent >= 100).count() } }
    pub fn visible_rows(&self) -> Vec<usize> { crate::grid::visible_task_rows(&self.proj, &self.filter, &self.grid_filter, self.prefs.hide_done, self.today) }
    pub fn primary(&self) -> Option<usize> { self.sel.first().copied().filter(|&i| i < self.proj.tasks.len()) }
    pub fn custom_cols(&self) -> Vec<Col> { (0..self.proj.custom_fields.len().min(255)).map(|k| Col::Custom(k as u8)).collect() }
    pub fn col_width(&self, c: Col) -> f32 { *self.col_w.get(&c).unwrap_or(&c.width()) }
    pub fn display_name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| self.proj.name.clone())
    }
    pub fn col_title(&self, c: Col) -> String {
        if self.prefs.simple {
            if let Some(p) = match c {
                Col::Name => Some("Task"), Col::Duration => Some("Length"), Col::Pred => Some("Comes after"),
                Col::Res => Some("Who"), Col::Slack => Some("Wiggle room"), Col::Pct => Some("Done"), _ => None,
            } { return p.into(); }
        }
        match c { Col::Custom(k) => self.proj.custom_fields.get(k as usize).map_or_else(String::new, |f| f.name.clone()), _ => c.title().into() }
    }

    fn load_project(&mut self, p: Project, path: Option<PathBuf>, mpp_base: Option<(PathBuf, Project)>, print: Option<u64>, sel: Vec<usize>) {
        self.proj = p;
        self.apply_column_prefs();
        (self.path, self.mpp_base, self.mpp_base_print, self.dirty) = (path, mpp_base, print, false);
        self.undo.clear(); self.redo.clear();
        self.sel = sel;
        (self.grid_scroll_x, self.board_scroll) = (0.0, 0.0);
        self.reset_view_for_project();
    }

    pub fn open_path(&mut self, path: PathBuf) {
        let print = crate::cli::is_mpp(&path).then(|| crate::files::file_fingerprint(&path)).flatten();
        match crate::files::open_any(&path) {
            Ok(mut p) => {
                let (n, src) = (p.tasks.len(), p.source.clone());
                let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                let template = ext == "mpt";
                if p.name.is_empty() { p.name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(); }
                let keep_path = matches!(ext.as_str(), "xml" | "mpp" | "mpx") || ext == crate::files::NATIVE_EXT;
                let base = (ext == "mpp" || template).then(|| (path.clone(), p.clone()));
                if !self.in_task_view() { self.view = View::Grid; }
                self.load_project(p, keep_path.then(|| path.clone()), base, print, if n > 0 { vec![0] } else { vec![] });
                if !self.proj.custom_fields.is_empty() {
                    let cols = self.task_columns();
                    if let Some(last) = cols.iter().rposition(|c| matches!(c, Col::Custom(_))) {
                        let w: f32 = cols[..=last].iter().map(|c| self.col_width(*c)).sum();
                        self.table_w = self.table_w.max((w + 4.0).min(1100.0));
                    }
                }
                if self.path.is_some() || template { self.remember_recent(&path); }
                let fname = path.file_name().unwrap_or_default().to_string_lossy();
                self.status = if template { format!("New project from the template {fname} ({n} tasks)") }
                    else if src.is_empty() { format!("Opened {fname} ({n} tasks)") }
                    else { format!("Opened {fname} – {src} – {n} tasks") };
            }
            Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't open the file".into(), text: e }),
        }
    }

    pub fn save_to(&mut self, path: PathBuf) -> bool {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        if matches!(ext.as_str(), "csv" | "ics") {
            match crate::files::save_any(&self.proj, &path, None) {
                Ok(_) => self.status = format!("Exported {name}. The plan itself isn't saved: CSV and calendar files keep only part of it."),
                Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't save".into(), text: e }),
            }
            return false;
        }
        let is_mpp = matches!(ext.as_str(), "mpp" | "mpt");
        let mut backup_note = String::new();
        if is_mpp && !ON_WEB && path.exists() && self.mpp_base.as_ref().is_some_and(|(src, _)| *src == path) {
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let backup = path.with_file_name(format!("{stem} (backup).{ext}"));
            if !backup.exists() && std::fs::copy(&path, &backup).is_ok() {
                backup_note = format!(" The original was kept as \"{}\".", backup.file_name().unwrap_or_default().to_string_lossy());
            }
        }
        let base = is_mpp.then(|| self.mpp_base.clone().filter(|(src, _)| crate::storage::exists(src))).flatten();
        let res = crate::files::save_any(&self.proj, &path, base.as_ref().map(|(src, b)| (src.as_path(), b, self.mpp_base_print)));
        match res {
            Ok(what) => {
                self.status = if is_mpp { format!("Saved {name} ({what}).{backup_note}") } else { format!("Saved {name}") };
                if is_mpp { (self.mpp_base, self.mpp_base_print) = (Some((path.clone(), self.proj.clone())), crate::files::file_fingerprint(&path)); }
                self.clear_recovery(); self.remember_recent(&path);
                if !ON_WEB { let (p, proj) = (path.clone(), self.proj.clone()); std::thread::spawn(move || { let _ = crate::history::record(&p, &proj); }); }
                (self.path, self.dirty) = (Some(path), false);
                true
            }
            Err(e) => { self.dialog = Some(Dialog::Message { title: if is_mpp { format!("Couldn't save as .{ext}") } else { "Couldn't save".into() }, text: e }); false }
        }
    }

    pub fn save(&mut self) -> bool { if let Some(p) = self.path.clone() { self.save_to(p) } else { self.save_as() } }

    pub fn save_as_default(&self) -> (String, &'static str) {
        let ext = self.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let first = match ext.as_str() {
            "mpp" => "mpp", "mpt" => "mpt", "mpx" => "mpx", "xml" => "xml",
            _ if self.mpp_base.is_some() => "mpp", _ => crate::files::NATIVE_EXT,
        };
        let stem = self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| sanitize(&self.proj.name));
        (stem, first)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_as(&mut self) -> bool {
        let (stem, first) = self.save_as_default();
        let mut filters = SAVE_FORMATS.to_vec();
        filters.sort_by_key(|f| f.1 != first);
        let mut dlg = rfd::FileDialog::new().set_title("Save Project As").set_file_name(format!("{stem}.{first}"));
        if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) { dlg = dlg.set_directory(dir); }
        for (label, ext) in &filters { dlg = dlg.add_filter(*label, &[*ext]); }
        dlg.save_file().is_some_and(|p| self.save_to(if p.extension().is_none() { p.with_extension(first) } else { p }))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn save_as(&mut self) -> bool {
        let (name, ext) = self.save_as_default();
        self.dialog = Some(Dialog::SaveAs { name, ext, then: None });
        false
    }

    pub fn export(&mut self, kind: Export) {
        let (ext, _title, _filter) = match kind {
            Export::Xml => ("xml", "Export as Project XML", "Project XML"),
            Export::Csv => ("csv", "Export task list as CSV", "CSV"),
            Export::Ics => ("ics", "Export tasks and milestones as a calendar", "iCalendar"),
        };
        let name = format!("{}.{ext}", sanitize(&self.proj.name));
        #[cfg(not(target_arch = "wasm32"))]
        let Some(p) = rfd::FileDialog::new().set_title(_title).set_file_name(&name).add_filter(_filter, &[ext]).save_file() else { return };
        #[cfg(target_arch = "wasm32")]
        let p = PathBuf::from(&name);
        match crate::files::save_any(&self.proj, &p, None) {
            Ok(_) => self.status = format!("Exported {}", p.file_name().unwrap_or_default().to_string_lossy()),
            Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't export".into(), text: e }),
        }
    }

    pub fn share_link(&mut self) {
        self.dialog = Some(match crate::share::link(&self.proj, &crate::share::web_base()) {
            Ok(link) => Dialog::ShareLink { link, copied: false },
            Err(e) => Dialog::Message { title: "Couldn't make a link".into(), text: e },
        });
    }

    pub fn open_shared(&mut self, link: &str) {
        match crate::share::open(link) {
            Ok(p) => {
                let sel = if p.tasks.is_empty() { vec![] } else { vec![0] };
                self.welcome_hidden = true;
                if !self.in_task_view() { self.view = View::Grid; }
                self.load_project(p, None, None, None, sel);
                self.status = format!("Opened “{}” from a shared link. Save it to keep your own copy.", self.proj.name);
            }
            Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't open the link".into(), text: e }),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn pick_open(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("Open Project");
        for (l, exts) in [
            ("All project files", &["mpp", "mpt", "mpx", "xml", "csv", "tsv", crate::files::NATIVE_EXT][..]),
            ("Microsoft Project (.mpp)", &["mpp"]), ("Microsoft Project template (.mpt)", &["mpt"]),
            ("MPX (.mpx)", &["mpx"]), ("Project XML (.xml)", &["xml"]),
            ("Task list (.csv, .tsv)", &["csv", "tsv"]), ("PlanDeck (.plandeck)", &[crate::files::NATIVE_EXT]),
        ] { dlg = dlg.add_filter(l, exts); }
        if let Some(p) = dlg.pick_file() { self.open_path(p); }
    }
    #[cfg(target_arch = "wasm32")]
    fn pick_open(&mut self) { crate::storage::pick_file(PLAN_FILES, "open"); }

    fn guarded(&mut self, a: Action) {
        if self.dirty { self.dialog = Some(Dialog::ConfirmDiscard { then: a, why: None }); } else { self.run_unguarded(a); }
    }

    pub fn run_unguarded(&mut self, a: Action) {
        match a {
            Action::New => {
                let mut p = Project::new_blank(self.today); p.schedule();
                if !matches!(self.view, View::Grid | View::Board | View::Gantt) { self.view = View::Grid; }
                self.load_project(p, None, None, None, vec![]);
                self.welcome_hidden = false;
                self.status = "New project – type a task name in the first row to start".into();
            }
            Action::LoadTemplate(id) => if let Some(p) = crate::templates::build(id, self.today) {
                self.load_project(p, None, None, None, vec![]);
                self.status = format!("Here's a plan for \"{}\". Change anything you like – click a name to rename it.", self.proj.name);
            },
            Action::RestoreRecovery => self.restore_recovery(),
            Action::OpenSharedLink(s) => self.open_shared(&s),
            Action::LoadSample => { let p = Project::sample(self.today); self.load_project(p, None, None, None, vec![0]); }
            Action::Open => self.pick_open(),
            Action::OpenPath(p) => self.open_path(p),
            Action::Quit => self.allow_close = true,
            Action::RestartToUpdate => match crate::update::relaunch(self.path.as_deref()) {
                Ok(()) => self.allow_close = true,
                Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't restart".into(), text: format!("{e}\n\nQuit PlanDeck and open it again to use the new version.") }),
            },
            _ => {}
        }
    }

    fn undo_redo(&mut self, is_undo: bool) {
        let (from, to) = if is_undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(p) = from.pop() else { return };
        let layout = (self.proj.grid_order.clone(), self.proj.grid_hidden.clone());
        to.push(std::mem::replace(&mut self.proj, p));
        (self.proj.grid_order, self.proj.grid_hidden) = layout;
        self.proj.schedule();
        self.dirty = true;
        self.sel.retain(|&i| i < self.proj.tasks.len());
        self.task_list_replaced();
        self.status = if is_undo { "Undo" } else { "Redo" }.into();
    }

    pub fn apply(&mut self, a: Action, ctx: &Context) {
        let n = self.proj.tasks.len();
        self.sel.retain(|&i| i < n);
        match a {
            Action::New | Action::Open | Action::OpenPath(_) | Action::LoadSample | Action::LoadTemplate(_) | Action::RestoreRecovery | Action::OpenSharedLink(_) => self.guarded(a),
            Action::DiscardRecovery => { self.discard_recovery(); self.status = "Thrown away".into(); }
            Action::StartBlank => {
                self.welcome_hidden = true;
                if self.proj.tasks.is_empty() {
                    if !matches!(self.view, View::Grid | View::Gantt) { self.view = View::Grid; }
                    self.start_edit(0, Col::Name);
                }
            }
            Action::ToggleSimple => {
                self.prefs.simple = !self.prefs.simple; self.save_prefs();
                if self.prefs.simple {
                    if !crate::modern::view_in_simple(self.view) { self.view = View::Grid; }
                    (self.show_critical, self.show_baseline, self.show_wbs) = (false, false, false);
                }
                self.status = if self.prefs.simple { "Simple mode: just the basics, in everyday words" } else { "All tools are showing, with Microsoft Project's names" }.into();
            }
            Action::SetScale(z) => { self.prefs.ui_scale = z; self.save_prefs(); }
            Action::SetZoom(z) => self.zoom_keep_center(z as i32 - self.zoom as i32),
            Action::LinkPair(pu, su) => self.do_after(pu, su),
            Action::MarkDone(i) if i < n => { self.sel = vec![i]; self.apply(Action::Percent(100), ctx); }
            Action::MarkDone(_) => {}
            Action::RevealTaskInfo(i) => { self.apply(Action::RevealTask(i), ctx); self.apply(Action::TaskInfo, ctx); }
            Action::ShowAttention => { let r = ctx.content_rect(); self.palette = None; self.menu = Some((Menu::Attention, pos2(r.center().x - 170.0, r.top() + 120.0))); }
            Action::ShowTips => { (self.prefs.tips_done, self.tip_step, self.dialog) = (false, 0, None); self.save_prefs(); }
            Action::Quit => if !self.dirty || self.quit_or_ask() { self.allow_close = true; ctx.send_viewport_cmd(ViewportCommand::Close); },
            Action::Save => { self.save(); }
            Action::SaveAs => { self.save_as(); }
            Action::ExportXml => self.export(Export::Xml),
            Action::ExportCsv => self.export(Export::Csv),
            Action::ExportIcs => self.export(Export::Ics),
            Action::ShareLink => self.share_link(),
            Action::Undo => self.undo_redo(true),
            Action::Redo => self.undo_redo(false),
            Action::Copy => { self.copy_selection(); }
            Action::Cut => if self.copy_selection() > 0 {
                let copied = self.task_clip.as_ref().map_or(0, |c| c.tasks.len());
                self.apply(Action::Delete, ctx);
                if copied > 0 { self.notify_undoable(format!("Cut {}", task_count(copied))); }
            },
            Action::Paste => self.paste_selection(),
            Action::Duplicate => self.duplicate_selection(),
            Action::InsertTask | Action::InsertMilestone | Action::InsertSummary => {
                self.checkpoint();
                let mut rows = self.sel.clone(); rows.sort();
                let (at, level) = if a == Action::InsertSummary {
                    let at = rows.first().copied().unwrap_or(n);
                    let lvl = if at < n { self.proj.tasks[at].level } else { 1 };
                    if let Some(&last) = rows.last() { for i in at..self.proj.subtree_end(last) { self.proj.tasks[i].level += 1; } }
                    (at, lvl)
                } else {
                    let at = self.primary().unwrap_or(n);
                    (at, if at < n { self.proj.tasks[at].level } else { self.proj.tasks.last().map_or(1, |t| t.level) })
                };
                let (uid, ms) = (self.proj.alloc_uid(), a == Action::InsertMilestone);
                let name = if a == Action::InsertSummary { "<New Summary Task>" } else if ms { "<New Milestone>" } else { "<New Task>" };
                self.proj.tasks.insert(at, Task { level, milestone: ms, ..Task::new(uid, name, if ms { 0 } else { self.proj.minutes_per_day }) });
                self.changed(); self.sel = vec![at]; self.view_tasks(); self.start_edit(at, Col::Name);
            }
            Action::Delete => {
                if self.view == View::Resources { return self.apply(Action::DeleteResource, ctx); }
                if self.sel.is_empty() { return; }
                self.checkpoint();
                let (rows, cnt) = (self.sel.clone(), self.sel.len());
                let first = rows.iter().min().copied().unwrap_or(0);
                self.proj.delete_rows(&rows);
                self.changed();
                self.sel = if self.proj.tasks.is_empty() { vec![] } else { vec![first.min(self.proj.tasks.len() - 1)] };
                self.notify_undoable(format!("Deleted {}", task_count(cnt)));
            }
            Action::Indent | Action::Outdent => {
                let mut rows = self.sel.clone(); rows.sort();
                if rows.is_empty() { return; }
                self.checkpoint();
                let mut done_until = 0usize;
                for r in rows {
                    if r < done_until || r >= self.proj.tasks.len() { continue; }
                    let end = self.proj.subtree_end(r);
                    done_until = end;
                    if a == Action::Indent {
                        if r > 0 && self.proj.tasks[r - 1].level >= self.proj.tasks[r].level { for i in r..end { self.proj.tasks[i].level += 1; } }
                    } else if self.proj.tasks[r].level > 1 {
                        for i in r..end { self.proj.tasks[i].level -= 1; }
                    }
                }
                self.drop_parent_links();
                self.changed();
            }
            Action::Link => {
                let mut rows = self.sel.clone(); rows.sort();
                if rows.len() < 2 { self.status = "Select two or more tasks to link them (hold Shift or Cmd/Ctrl while clicking).".into(); return; }
                let (before, mut made) = (self.proj.clone(), 0);
                for w in rows.windows(2) {
                    let (pu, su) = (self.proj.tasks[w[0]].uid, self.proj.tasks[w[1]].uid);
                    if !self.proj.tasks[w[1]].preds.iter().any(|l| l.pred == pu) && !self.proj.creates_cycle(pu, su) {
                        self.proj.tasks[w[1]].preds.push(crate::model::Link { pred: pu, kind: LinkType::FS, lag: 0 });
                        made += 1;
                    }
                }
                if made == 0 { self.status = "Those tasks are already linked.".into(); return; }
                let now = std::mem::replace(&mut self.proj, before);
                self.checkpoint(); self.proj = now; self.changed();
                self.status = format!("Linked {made} pair{}", if made == 1 { "" } else { "s" });
            }
            Action::Unlink => {
                if self.sel.is_empty() { return; }
                self.notify_undoable("Removed the links".into()); self.checkpoint();
                let uids: Vec<u32> = self.sel.iter().map(|&i| self.proj.tasks[i].uid).collect();
                for t in &mut self.proj.tasks {
                    if uids.len() == 1 { if t.uid == uids[0] { t.preds.clear(); } else { t.preds.retain(|l| l.pred != uids[0]); } }
                    else if uids.contains(&t.uid) { t.preds.retain(|l| !uids.contains(&l.pred)); }
                }
                self.changed();
            }
            Action::Percent(p) => {
                if self.sel.is_empty() { return; }
                self.checkpoint();
                let was_done: Vec<bool> = self.proj.tasks.iter().map(|t| t.percent >= 100).collect();
                for i in self.sel.clone() { for j in i..self.proj.subtree_end(i) { self.proj.set_percent(j, p); } }
                self.changed();
                if self.proj.tasks.iter().enumerate().any(|(i, t)| !t.summary && t.percent >= 100 && !was_done.get(i).copied().unwrap_or(true)) {
                    let all = self.proj.tasks.iter().filter(|t| !t.summary).all(|t| t.percent >= 100);
                    self.celebrate(ctx, all);
                    if all { self.status = "Everything is done – well done!".into(); }
                    else if self.sel.len() == 1 { self.notify_undoable(format!("\"{}\" is done!", self.proj.tasks[self.sel[0]].name)); }
                }
            }
            Action::SetMode(m) => {
                if self.sel.is_empty() { return; }
                self.checkpoint();
                for i in self.sel.clone() {
                    let t = &mut self.proj.tasks[i];
                    if !t.summary { if m == TaskMode::Manual && t.mode == TaskMode::Auto { t.manual_start = Some(t.start); } t.mode = m; }
                }
                self.changed();
            }
            Action::TaskInfo | Action::Notes => if let Some(i) = self.primary() {
                let mut st = crate::dialogs::TaskInfoState::from_task(&self.proj, i);
                if a == Action::Notes { st.tab = 4; }
                self.dialog = Some(Dialog::TaskInfo(st));
            } else { self.status = "Select a task first.".into(); },
            Action::ScrollToTask => if let Some(i) = self.primary() {
                let x = ((self.proj.tasks[i].start - self.origin()).num_minutes() as f32 / 1440.0) * self.ppd();
                self.scroll_x = (x - 40.0).max(0.0);
                if !matches!(self.view, View::Gantt | View::Tracking) { self.view = View::Gantt; }
                self.pending_scroll_to = Some(i);
            },
            Action::SetView(v) => {
                if ON_WEB && v == View::Assistant { return; }
                if self.simple() && !crate::modern::view_in_simple(v) {
                    self.status = format!("{} is one of the extra views – turn off Simple mode in the sidebar to see it.", crate::modern::view_title(v).0);
                    return;
                }
                (self.view, self.edit) = (v, None);
                if v == View::Assistant { self.assistant.focus_input = true; }
                if v == View::Tracking { self.show_critical = true; }
            }
            Action::ZoomIn => self.zoom_keep_center(1),
            Action::ZoomOut => self.zoom_keep_center(-1),
            Action::ZoomEntire => {
                let (s, f) = (self.proj.start_moment(), self.proj.finish_date());
                let want = self.gantt_w.max(200.0) / (((f - s).num_minutes() as f32 / 1440.0).max(1.0) + 4.0);
                self.zoom = ZOOMS.iter().enumerate().filter(|(_, &v)| v <= want).map(|(k, _)| k).last().unwrap_or(0);
                self.scroll_x = (((s - self.origin()).num_minutes() as f32 / 1440.0 - 2.0) * self.ppd()).max(0.0);
            }
            Action::ProjectInfo => self.dialog = Some(Dialog::ProjectInfo(crate::dialogs::ProjectInfoState::from(&self.proj))),
            Action::WorkingTime => self.dialog = Some(Dialog::WorkingTime(crate::dialogs::WorkingTimeState::from(&self.proj))),
            Action::SetBaseline => { self.checkpoint(); self.proj.set_baseline(); (self.dirty, self.show_baseline) = (true, true); self.status = "Baseline saved for all tasks".into(); }
            Action::ClearBaseline => { self.checkpoint(); for t in &mut self.proj.tasks { t.baseline = None; } self.dirty = true; self.notify_undoable("Baseline cleared".into()); }
            Action::AddResource => {
                self.checkpoint();
                let (uid, name) = (self.proj.alloc_res_uid(), format!("Resource {}", self.proj.resources.len() + 1));
                self.proj.resources.push(Resource::new(uid, &name));
                self.proj.ensure_resource_calendar(uid);
                let r = self.proj.resources.len() - 1;
                (self.dirty, self.view, self.res_sel) = (true, View::Resources, Some(r));
                self.edit = Some(CellEdit { row: r, col: Col::Name, text: name, focused: false, resource: true, rcol: 1 });
            }
            Action::DeleteResource => if let Some(r) = self.res_sel.filter(|&r| r < self.proj.resources.len()) {
                self.checkpoint(); self.proj.delete_resource(r); self.changed();
                self.res_sel = (!self.proj.resources.is_empty()).then(|| r.min(self.proj.resources.len() - 1));
                self.notify_undoable("Removed the person from the project".into());
            } else { self.status = "Select a resource in the Resource Sheet first.".into(); },
            Action::ExpandAll | Action::CollapseAll => {
                let c = a == Action::CollapseAll;
                if self.view == View::Grid && self.prefs.grid_group != GridGroup::None {
                    self.grid_groups_closed = if c {
                        crate::grid::build_grid_rows(&self.proj, &self.filter, &self.grid_filter, self.prefs.hide_done, self.today, self.prefs.grid_group, &self.prefs.grid_sort, &Default::default())
                            .into_iter().filter_map(|r| match r { crate::grid::GridRow::Group { key, .. } => Some(key), _ => None }).collect()
                    } else { Default::default() };
                } else {
                    for t in &mut self.proj.tasks { t.collapsed = c && t.summary; }
                }
                if c { self.sel.clear(); }
            }
            Action::MoveUp | Action::MoveDown => self.move_block(a == Action::MoveUp),
            Action::About => self.dialog = Some(Dialog::About),
            Action::GetDesktop => self.dialog = Some(Dialog::GetDesktop),
            Action::ShowForecast => self.open_forecast(ctx),
            Action::Rescue => self.open_rescue(ctx),
            Action::ShowHistory => self.open_history(),
            Action::CompareFile => self.open_compare(),
            Action::MergeFile => self.open_merge(None),
            Action::StatusReport => self.open_report(),
            Action::CheckForUpdates => { self.updater.check_now(); self.status = "Checking for updates…".into(); }
            Action::InstallUpdate => if let Some(r) = self.updater.offered() { self.updater.install(r); },
            Action::RestartToUpdate => self.guarded(Action::RestartToUpdate),
            Action::SkipUpdate => {
                if let Some(r) = self.updater.offered() {
                    self.prefs.skip_version = r.version.clone(); self.save_prefs();
                    self.status = format!("PlanDeck {} won't be offered again. Settings → Check for updates finds it.", r.version);
                }
                self.updater.dismiss();
            }
            Action::DismissUpdate => self.updater.dismiss(),
            Action::OpenUpdatePage => crate::update::open_page(&self.updater.offered().map_or_else(|| crate::update::RELEASES_PAGE.into(), |r| r.page)),
            Action::ToggleAutoUpdate => {
                self.prefs.manual_updates = !self.prefs.manual_updates; self.save_prefs();
                self.status = if self.prefs.manual_updates { "PlanDeck will tell you about new versions instead of installing them." } else { "New versions will be installed in the background." }.into();
            }
            Action::MoveColumn(c, to) => self.move_grid_column(c, to),
            Action::ShowColumn(c, show) => self.show_grid_column(c, show),
            Action::AutoFitColumn(c) => self.auto_fit_grid_column(c, ctx),
            Action::AutoFitColumns => self.auto_fit_grid_columns(ctx),
            Action::SortGrid(c, desc, add) => self.sort_grid_column(c, desc, add),
            Action::RemoveGridSort(c) => self.remove_grid_sort(c),
            Action::ReverseGridSort(c) => self.reverse_grid_sort(c),
            Action::ClearGridSort => self.clear_grid_sort(),
            Action::ClearGridFilters => self.clear_grid_filters(),
            Action::ResetGridView => self.reset_grid_view(),
            Action::SaveGridView => {
                let n = (self.prefs.saved_views.len() + 1..).find(|n| !self.prefs.saved_views.iter().any(|v| v.name.eq_ignore_ascii_case(&format!("View {n}")))).unwrap();
                self.dialog = Some(Dialog::SaveView { name: format!("View {n}"), error: String::new() });
            }
            Action::ApplyGridView(k) => self.apply_saved_view(k),
            Action::DeleteGridView(k) => self.delete_saved_view(k),
            Action::ResetColumns => {
                self.table_order.clear(); self.proj.grid_order.clear(); self.proj.grid_hidden.clear();
                self.prefs.grid_order.clear(); self.prefs.grid_hidden.clear(); self.prefs.table_order.clear();
                self.save_prefs(); self.status = "Columns are back in their original order.".into();
            }
            Action::AssignResources => {}
            Action::ToggleCritical => { self.show_critical = !self.show_critical; self.status = if self.show_critical { "Critical path highlighted" } else { "Critical path hidden" }.into(); }
            Action::ToggleBaseline => {
                self.show_baseline = !self.show_baseline;
                if self.show_baseline && self.proj.tasks.iter().all(|t| t.baseline.is_none()) { self.status = "No baseline yet – use Set baseline to save the current plan.".into(); }
            }
            Action::ToggleSummaryCards => { self.prefs.hide_summary = !self.prefs.hide_summary; self.save_prefs(); }
            Action::ToggleDoneTasks => {
                self.prefs.hide_done = !self.prefs.hide_done; self.save_prefs();
                (self.grid_scroll_y, self.scroll_y) = (0.0, 0.0);
                if self.prefs.hide_done {
                    let vis = self.visible_rows();
                    self.sel.retain(|i| vis.binary_search(i).is_ok());
                    self.status = match self.hidden_done_count() {
                        0 => "Completed tasks will be hidden – none are complete yet.".into(),
                        1 => "1 completed task hidden".into(),
                        n => format!("{n} completed tasks hidden"),
                    };
                } else { self.status = "Showing completed tasks".into(); }
            }
            Action::ToggleTimelineStrip => self.show_timeline = !self.show_timeline,
            Action::ToggleSidebar if self.compact => self.drawer_open = !self.drawer_open,
            Action::ToggleSidebar => { self.prefs.sidebar_collapsed = !self.prefs.sidebar_collapsed; self.save_prefs(); }
            Action::SetTheme(m) => { self.prefs.theme = m; self.save_prefs(); self.status = format!("Theme: {}", m.label()); }
            Action::SetAutoSave(m) => { self.prefs.autosave_seconds = m; self.set_autosave(true); }
            Action::ToggleAutoSave => { let on = self.prefs.autosave && self.path.is_some(); self.set_autosave(!on); }
            Action::CommandPalette => { self.menu = None; self.palette = self.palette.is_none().then(Default::default); }
            Action::OpenMenu(m) => {
                if matches!(m, Menu::Sort | Menu::Group | Menu::Views) || !matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet) { self.view = View::Grid; }
                let r = ctx.content_rect();
                (self.palette, self.menu) = (None, Some((m, pos2((r.right() - 300.0).max(r.left() + 12.0), r.top() + 120.0))));
            }
            Action::FocusSearch => self.focus_search = true,
            Action::GoToToday => match self.view {
                View::Calendar => self.cal_month = self.today,
                View::Workload => self.work_scroll_x = self.work_today_scroll,
                _ => {
                    if !matches!(self.view, View::Gantt | View::Tracking) { self.view = View::Gantt; }
                    let x = ((self.today.and_hms_opt(0, 0, 0).unwrap() - self.origin()).num_minutes() as f32 / 1440.0) * self.ppd();
                    self.scroll_x = (x - self.gantt_w / 3.0).max(0.0);
                }
            },
            Action::RevealTask(i) if i < n => {
                let parents = self.proj.parents();
                let mut j = parents[i];
                while let Some(k) = j { self.proj.tasks[k].collapsed = false; j = parents[k]; }
                if !self.task_matches(i) { self.filter.clear(); }
                if !crate::grid::filter_matches(&self.proj, &self.grid_filter, i, self.today) { self.grid_filter = GridFilter::default(); }
                if self.done_hidden(i) { self.prefs.hide_done = false; self.save_prefs(); }
                if self.prefs.grid_group != GridGroup::None {
                    if self.proj.tasks[i].summary { self.prefs.grid_group = GridGroup::None; self.save_prefs(); }
                    else if let Some(key) = self.grid_group_key(i) { self.grid_groups_closed.remove(&key); }
                }
                (self.sel, self.anchor, self.pending_scroll_to) = (vec![i], Some(i), Some(i));
                if !self.in_task_view() { self.view = View::Grid; }
                if matches!(self.view, View::Gantt | View::Tracking) {
                    let x = ((self.proj.tasks[i].start - self.origin()).num_minutes() as f32 / 1440.0) * self.ppd();
                    if x < self.scroll_x || x > self.scroll_x + self.gantt_w - 60.0 { self.scroll_x = (x - 80.0).max(0.0); }
                }
            }
            Action::RevealTask(_) => {}
            Action::SelectAll => if self.view != View::Resources {
                self.sel = if self.view == View::Grid { self.grid_task_rows() } else { self.visible_rows() };
                self.anchor = self.sel.first().copied();
            },
        }
    }

    fn view_tasks(&mut self) { if !matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet) { self.view = View::Grid; } }
    fn in_task_view(&self) -> bool { matches!(self.view, View::Grid | View::Board | View::Gantt | View::Tracking | View::TaskSheet) }

    pub fn zoom_keep_center(&mut self, dir: i32) {
        let center_days = (self.scroll_x + self.gantt_w / 2.0) / self.ppd();
        self.zoom = (self.zoom as i32 + dir).clamp(0, ZOOMS.len() as i32 - 1) as usize;
        self.scroll_x = (center_days * self.ppd() - self.gantt_w / 2.0).max(0.0);
    }

    fn drop_parent_links(&mut self) {
        let parents = self.proj.parents();
        for i in 0..self.proj.tasks.len() {
            let (mut anc, mut j) = (vec![], parents[i]);
            while let Some(k) = j { anc.push(self.proj.tasks[k].uid); j = parents[k]; }
            let uid = self.proj.tasks[i].uid;
            let kids: Vec<u32> = (i + 1..self.proj.subtree_end(i)).map(|k| self.proj.tasks[k].uid).collect();
            self.proj.tasks[i].preds.retain(|l| !anc.contains(&l.pred) && !kids.contains(&l.pred) && l.pred != uid);
        }
    }

    fn copy_selection(&mut self) -> usize {
        if !self.in_task_view() { self.status = "Open the Grid, Gantt or Board to copy tasks.".into(); return 0; }
        let clip = self.proj.copy_rows(&self.sel);
        if clip.is_empty() { self.status = "Select the tasks to copy first.".into(); return 0; }
        let n = clip.tasks.len();
        self.task_clip = Some(clip);
        self.status = format!("Copied {}", task_count(n));
        n
    }

    fn paste_selection(&mut self) {
        if !self.in_task_view() { self.status = "Open the Grid, Gantt or Board to paste tasks.".into(); return; }
        let Some(clip) = self.task_clip.clone() else { self.status = "Nothing to paste – copy or cut tasks first.".into(); return };
        let (at, level) = self.proj.selection_roots(&self.sel).last().map_or((self.proj.tasks.len(), 1), |&last| (self.proj.subtree_end(last), self.proj.tasks[last].level));
        let new_people = clip.resources.iter().filter(|r| !self.proj.resources.iter().any(|x| x.name.eq_ignore_ascii_case(&r.name))).count();
        self.checkpoint();
        let roots = self.proj.paste_rows(&clip, at, level);
        self.changed(); self.select_pasted(roots);
        let extra = if new_people > 0 { format!(" and added {new_people} {}", if new_people == 1 { "person" } else { "people" }) } else { String::new() };
        self.notify_undoable(format!("Pasted {}{extra}", task_count(clip.tasks.len())));
    }

    fn duplicate_selection(&mut self) {
        if !self.in_task_view() { self.status = "Open the Grid, Gantt or Board to duplicate tasks.".into(); return; }
        let roots = self.proj.selection_roots(&self.sel);
        let Some(&last) = roots.last() else { self.status = "Select the tasks to duplicate first.".into(); return };
        let clip = self.proj.copy_rows(&roots);
        let (at, level) = (self.proj.subtree_end(last), self.proj.tasks[last].level);
        self.checkpoint();
        let rows = self.proj.paste_rows(&clip, at, level);
        self.changed(); self.select_pasted(rows);
        self.notify_undoable(format!("Duplicated {}", task_count(clip.tasks.len())));
    }

    fn select_pasted(&mut self, roots: Vec<usize>) {
        self.anchor = roots.first().copied(); self.pending_scroll_to = self.anchor; self.sel = roots; self.view_tasks();
    }

    fn move_block(&mut self, up: bool) {
        let Some(i) = self.primary() else { return };
        let (lvl, end) = (self.proj.tasks[i].level, self.proj.subtree_end(i));
        let target = if up {
            (0..i).rev().take_while(|&j| self.proj.tasks[j].level >= lvl).find(|&j| self.proj.tasks[j].level == lvl)
        } else if end < self.proj.tasks.len() && self.proj.tasks[end].level == lvl {
            Some(self.proj.subtree_end(end) - (end - i))
        } else { None };
        let Some(dest) = target else { return };
        self.checkpoint();
        let block: Vec<Task> = self.proj.tasks.drain(i..end).collect();
        self.proj.tasks.splice(dest..dest, block);
        self.changed(); self.sel = vec![dest];
    }

    pub fn start_edit(&mut self, row: usize, col: Col) {
        if !col.editable() { return; }
        let text = if row < self.proj.tasks.len() {
            if self.proj.tasks[row].summary && matches!(col, Col::Duration | Col::Finish | Col::Pct | Col::Start) {
                self.status = "Summary task values are calculated from their subtasks.".into();
                return;
            }
            self.cell_text(row, col)
        } else if col == Col::Name { String::new() } else { return };
        let text = if col == Col::Pct { text.trim_end_matches('%').to_string() } else { text };
        self.edit = Some(CellEdit { row, col, text, focused: false, resource: false, rcol: 0 });
    }

    pub fn cell_text(&self, row: usize, col: Col) -> String {
        let (p, t) = (&self.proj, &self.proj.tasks[row]);
        match col {
            Col::Id => (row + 1).to_string(),
            Col::Info | Col::Mode => String::new(),
            Col::Wbs => p.wbs_numbers()[row].clone(),
            Col::Name => t.name.clone(),
            Col::Duration => p.fmt_dur(t.duration),
            Col::Start => fmt_date(t.start),
            Col::Finish => fmt_date(t.finish),
            Col::Pred => p.pred_text(t),
            Col::Res => p.resource_names(t),
            Col::Pct => format!("{}%", t.percent),
            Col::Work => format!("{} hrs", fmt_num(p.rollup_cost_work()[row].1)),
            Col::Cost => money(p.rollup_cost_work()[row].0, &p.currency),
            Col::Slack => p.fmt_dur(t.slack.max(0)),
            Col::BStart => t.baseline.map_or_else(|| "NA".into(), |b| fmt_date(b.0)),
            Col::BFinish => t.baseline.map_or_else(|| "NA".into(), |b| fmt_date(b.1)),
            Col::Custom(k) => p.custom_value(row, k as usize).to_string(),
        }
    }

    pub fn commit_edit(&mut self, e: &CellEdit) -> bool {
        let (n, text) = (self.proj.tasks.len(), e.text.trim().to_string());
        if e.row >= n {
            if e.col != Col::Name || text.is_empty() { return true; }
            self.checkpoint();
            let q = crate::easy::parse_quick_add(&self.proj, &text, self.today, None);
            let uid = self.proj.alloc_uid();
            let level = self.proj.tasks.last().map_or(1, |l| if l.summary { l.level + 1 } else { l.level });
            self.proj.tasks.push(Task { level, ..Task::new(uid, &q.name, self.proj.minutes_per_day) });
            self.welcome_hidden = true;
            if let Some(said) = self.apply_quick_add(n, &q) { self.notify_undoable(format!("Added \"{}\": {said}", q.name)); }
            self.changed(); self.sel = vec![n];
            return true;
        }
        let cur = self.cell_text(e.row, e.col);
        if text == (if e.col == Col::Pct { cur.trim_end_matches('%') } else { &cur }).trim() { return true; }
        match e.col {
            Col::Name => {
                self.checkpoint();
                if matches!(self.proj.tasks[e.row].name.as_str(), "<New Task>" | "<New Milestone>") && !self.proj.tasks[e.row].summary {
                    let q = crate::easy::parse_quick_add(&self.proj, &text, self.today, Some(e.row));
                    self.proj.tasks[e.row].name = q.name.clone();
                    if let Some(said) = self.apply_quick_add(e.row, &q) { self.notify_undoable(format!("Added \"{}\": {said}", q.name)); }
                } else { self.proj.tasks[e.row].name = text; }
            }
            Col::Duration => match self.proj.parse_dur(&text) {
                Some(d) if d >= 0 => { self.checkpoint(); self.proj.set_duration(e.row, d); }
                _ => { self.status = format!("'{text}' isn't a valid duration. Try 3d, 2w, 4h or 1.5 days."); return false; }
            },
            Col::Start => match parse_date(&text) {
                Some(d) => { self.checkpoint(); let dt = self.proj.task_calendar(&self.proj.tasks[e.row]).day_start(d); self.proj.set_start(e.row, dt); }
                None => { self.status = format!("'{text}' isn't a date I can read. Try 2026-12-07 or 7 Dec 2026."); return false; }
            },
            Col::Finish => match parse_date(&text) {
                Some(d) => {
                    let cal = self.proj.task_calendar(&self.proj.tasks[e.row]);
                    let dur = cal.work_between(self.proj.tasks[e.row].start, cal.day_end(d));
                    if dur < 0 { self.status = "The finish can't be before the start.".into(); return false; }
                    self.checkpoint(); self.proj.set_duration(e.row, dur);
                }
                None => { self.status = format!("'{text}' isn't a date I can read."); return false; }
            },
            Col::Pred => match self.proj.parse_preds(e.row, &text) {
                Ok(l) => { self.checkpoint(); self.proj.tasks[e.row].preds = l; }
                Err(m) => { self.dialog = Some(Dialog::Message { title: "Predecessors".into(), text: m }); return false; }
            },
            Col::Res => { self.checkpoint(); self.proj.set_resource_names(e.row, &text); }
            Col::Pct => match text.trim_end_matches('%').trim().parse::<f64>() {
                Ok(v) if (0.0..=100.0).contains(&v) => { self.checkpoint(); self.proj.set_percent(e.row, v.round() as u8); }
                _ => { self.status = "Enter a percentage between 0 and 100.".into(); return false; }
            },
            Col::Custom(k) => match self.proj.custom_input(k as usize, &text) {
                Ok(v) => { self.checkpoint(); self.proj.set_custom_value(e.row, k as usize, v); }
                Err(why) => { self.status = why.into(); return false; }
            },
            _ => return true,
        }
        self.changed();
        true
    }
}

pub fn sanitize(s: &str) -> String {
    let s: String = s.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    if s.trim().is_empty() { "Project".into() } else { s.trim().to_string() }
}

fn task_count(n: usize) -> String { format!("{n} task{}", if n == 1 { "" } else { "s" }) }
