//! Application state, file handling and actions.

use crate::dialogs::Dialog;
use crate::model::*;
use chrono::{Duration, NaiveDate};
use egui::*;
use std::path::PathBuf;
pub use crate::theme::{deepen, mix, phase, th};

pub const ROW_H: f32 = 30.0;
pub const HEADER_H: f32 = 44.0;

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum View {
    Grid,
    Board,
    Gantt,
    Tracking,
    TaskSheet,
    Resources,
    Network,
    Calendar,
}

impl View {
    pub fn label(self) -> &'static str {
        match self {
            View::Grid => "th().line",
            View::Board => "BOARD",
            View::Gantt => "GANTT CHART",
            View::Tracking => "TRACKING GANTT",
            View::TaskSheet => "TASK SHEET",
            View::Resources => "RESOURCE SHEET",
            View::Network => "NETWORK DIAGRAM",
            View::Calendar => "CALENDAR",
        }
    }
}

#[allow(dead_code)]
#[derive(PartialEq, Clone, Copy)]
pub enum Tab {
    File,
    Task,
    Resource,
    Project,
    View,
    Format,
}

#[derive(Clone, Copy, PartialEq, Debug, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Col {
    Id,
    Info,
    Mode,
    Wbs,
    Name,
    Duration,
    Start,
    Finish,
    Pred,
    Res,
    Pct,
    Work,
    Cost,
    Slack,
    BStart,
    BFinish,
    /// A custom field defined by the project (index into `Project::custom_fields`).
    Custom(u8),
}

impl Col {
    pub fn title(self) -> &'static str {
        match self {
            Col::Id => "",
            Col::Info => "i",
            Col::Mode => "Mode",
            Col::Wbs => "WBS",
            Col::Name => "Task Name",
            Col::Duration => "Duration",
            Col::Start => "Start",
            Col::Finish => "Finish",
            Col::Pred => "Predecessors",
            Col::Res => "Resource Names",
            Col::Pct => "% Complete",
            Col::Work => "Work",
            Col::Cost => "Cost",
            Col::Slack => "Total Slack",
            Col::BStart => "Baseline Start",
            Col::BFinish => "Baseline Finish",
            Col::Custom(_) => "Custom",
        }
    }
    pub fn width(self) -> f32 {
        match self {
            Col::Id => 36.0,
            Col::Info => 26.0,
            Col::Mode => 56.0,
            Col::Wbs => 46.0,
            Col::Name => 200.0,
            Col::Duration => 72.0,
            Col::Start => 132.0,
            Col::Finish => 132.0,
            Col::Pred => 92.0,
            Col::Res => 150.0,
            Col::Pct => 80.0,
            Col::Work => 70.0,
            Col::Cost => 90.0,
            Col::Slack => 80.0,
            Col::BStart => 132.0,
            Col::BFinish => 132.0,
            Col::Custom(_) => 130.0,
        }
    }
    /// Columns that can be dragged to a new place (all but the row number and indicators).
    pub fn movable(self) -> bool {
        !matches!(self, Col::Id | Col::Info)
    }
    pub fn editable(self) -> bool {
        matches!(self, Col::Name | Col::Duration | Col::Start | Col::Finish | Col::Pred | Col::Res | Col::Pct | Col::Custom(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    New,
    Open,
    OpenPath(PathBuf),
    Save,
    SaveAs,
    ExportXml,
    ExportCsv,
    Undo,
    Redo,
    InsertTask,
    InsertMilestone,
    InsertSummary,
    Delete,
    Indent,
    Outdent,
    Link,
    Unlink,
    Percent(u8),
    SetMode(TaskMode),
    TaskInfo,
    Notes,
    ScrollToTask,
    SetView(View),
    ZoomIn,
    ZoomOut,
    ZoomEntire,
    ProjectInfo,
    WorkingTime,
    SetBaseline,
    ClearBaseline,
    AddResource,
    DeleteResource,
    ExpandAll,
    CollapseAll,
    MoveUp,
    MoveDown,
    About,
    Quit,
    LoadSample,
    AssignResources,
    /// Move a Grid column to a new position among the movable columns.
    MoveColumn(crate::grid::GCol, usize),
    ShowColumn(crate::grid::GCol, bool),
    ResetColumns,
    ToggleCritical,
    ToggleBaseline,
    ToggleSummaryCards,
    ToggleTimelineStrip,
    ToggleSidebar,
    SetTheme(crate::theme::ThemeMode),
    CommandPalette,
    SelectAll,
    FocusSearch,
    GoToToday,
    /// Select a task, open its outline and bring it into view.
    RevealTask(usize),
    CheckForUpdates,
    /// Download and install the new version that was offered.
    InstallUpdate,
    /// Quit and start the installed new version.
    RestartToUpdate,
    SkipUpdate,
    DismissUpdate,
    OpenUpdatePage,
    ToggleAutoUpdate,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DragKind {
    Move,
    Resize,
    Link,
}

#[derive(Clone, Debug)]
pub struct BarDrag {
    pub row: usize,
    pub kind: DragKind,
    pub origin: Pos2,
    pub cur: Pos2,
}

#[derive(Clone, Debug)]
pub struct CellEdit {
    pub row: usize,
    pub col: Col,
    pub text: String,
    pub focused: bool,
    pub resource: bool,
    pub rcol: u8,
}

/// Pop-up menus of the window chrome.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Menu {
    Launcher,
    Settings,
    Row(usize),
    Column(crate::grid::GCol),
}

/// Settings kept between sessions (column layout).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub grid_order: Vec<String>,
    #[serde(default)]
    pub grid_hidden: Vec<String>,
    #[serde(default)]
    pub table_order: Vec<Col>,
    /// Recently opened or saved project files, newest first.
    #[serde(default)]
    pub recent: Vec<String>,
    #[serde(default)]
    pub theme: crate::theme::ThemeMode,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub hide_summary: bool,
    /// Only tell about new versions instead of installing them in the background.
    #[serde(default)]
    pub manual_updates: bool,
    /// A version the person chose to skip; it isn't offered again.
    #[serde(default)]
    pub skip_version: String,
}

pub fn prefs_path() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join("PlanDeck").join("settings.json"))
}

pub struct Screenshot {
    pub path: PathBuf,
    pub frames: u32,
    pub requested: bool,
}

pub struct PlanApp {
    pub proj: Project,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub undo: Vec<Project>,
    pub redo: Vec<Project>,
    pub view: View,
    pub tab: Tab,
    pub sel: Vec<usize>,
    pub anchor: Option<usize>,
    pub res_sel: Option<usize>,
    pub edit: Option<CellEdit>,
    pub zoom: usize,
    pub table_w: f32,
    pub scroll_y: f32,
    pub scroll_x: f32,
    pub res_scroll_y: f32,
    pub show_timeline: bool,
    pub show_critical: bool,
    pub show_wbs: bool,
    pub show_baseline: bool,
    pub col_w: std::collections::HashMap<Col, f32>,
    pub dialog: Option<Dialog>,
    pub actions: Vec<Action>,
    pub status: String,
    pub drag: Option<BarDrag>,
    pub shot: Option<Screenshot>,
    pub last_title: String,
    pub net_offset: Vec2,
    pub cal_month: NaiveDate,
    pub pending_scroll_to: Option<usize>,
    pub gantt_w: f32,
    pub allow_close: bool,
    pub today: NaiveDate,
    pub menu: Option<(Menu, Pos2)>,
    pub grid_scroll_y: f32,
    pub grid_scroll_x: f32,
    pub board_scroll: f32,
    pub board_drag: Option<usize>,
    pub col_drag: Option<crate::grid::GCol>,
    /// The .mpp file the project came from and the project as it was read; saving back to
    /// .mpp updates a copy of that file with the changes.
    pub mpp_base: Option<(PathBuf, Project)>,
    pub prefs: Prefs,
    /// User order of the task table columns (Timeline / Sheet views).
    pub table_order: Vec<Col>,
    pub table_col_drag: Option<Col>,
    pub toast_text: String,
    pub toast_at: f64,
    /// The current notification offers an Undo button.
    pub toast_undo: bool,
    /// Set by an action whose message should offer Undo.
    pub offer_undo: bool,
    /// Text typed in the search box; only matching tasks (and their outline parents) are shown.
    pub filter: String,
    pub focus_search: bool,
    pub palette: Option<crate::modern::Palette>,
    /// Whether the dark theme is currently applied (None before the first frame).
    pub dark_applied: Option<bool>,
    pub updater: crate::update::Updater,
}

pub const ZOOMS: [f32; 8] = [1.5, 3.0, 6.0, 10.0, 16.0, 24.0, 36.0, 56.0];

impl PlanApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>, shot: Option<PathBuf>) -> PlanApp {
        let ctx = &cc.egui_ctx;
        crate::modern::install_fonts(ctx);
        crate::theme::apply(ctx, false);
        let today = chrono::Local::now().date_naive();
        let mut app = PlanApp {
            proj: Project::sample(today),
            path: None,
            dirty: false,
            undo: vec![],
            redo: vec![],
            view: View::Grid,
            tab: Tab::Task,
            sel: vec![],
            anchor: None,
            res_sel: None,
            edit: None,
            zoom: 5,
            table_w: 760.0,
            scroll_y: 0.0,
            scroll_x: 0.0,
            res_scroll_y: 0.0,
            show_timeline: false,
            show_critical: false,
            show_wbs: false,
            show_baseline: false,
            col_w: Default::default(),
            dialog: None,
            actions: vec![],
            status: "Ready".into(),
            drag: None,
            shot: shot.map(|p| Screenshot { path: p, frames: 0, requested: false }),
            last_title: String::new(),
            net_offset: vec2(20.0, 20.0),
            cal_month: today,
            pending_scroll_to: None,
            gantt_w: 800.0,
            allow_close: false,
            today,
            menu: None,
            grid_scroll_y: 0.0,
            grid_scroll_x: 0.0,
            board_scroll: 0.0,
            board_drag: None,
            col_drag: None,
            mpp_base: None,
            prefs: Prefs::default(),
            table_order: vec![],
            table_col_drag: None,
            toast_text: "Ready".into(),
            toast_at: 0.0,
            toast_undo: false,
            offer_undo: false,
            filter: String::new(),
            focus_search: false,
            palette: None,
            dark_applied: None,
            updater: crate::update::Updater::inert(ctx),
        };
        app.sel = vec![6];
        app.prefs = prefs_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        // No update checks while taking screenshots.
        if app.shot.is_none() {
            app.updater = crate::update::Updater::start(ctx, !app.prefs.manual_updates, app.prefs.skip_version.clone());
        }
        app.table_order = app.prefs.table_order.clone();
        app.apply_column_prefs();
        app.reset_view_for_project();
        if let Some(p) = open {
            app.open_path(p);
        }
        // Optional start-up view (used for checking the other views).
        if let Ok(v) = std::env::var("PLANDECK_VIEW") {
            let (view, tab) = match v.as_str() {
                "tracking" => (View::Tracking, Tab::View),
                "sheet" => (View::TaskSheet, Tab::View),
                "resources" => (View::Resources, Tab::Resource),
                "network" => (View::Network, Tab::View),
                "calendar" => (View::Calendar, Tab::View),
                "project" => (View::Gantt, Tab::Project),
                "gantt" | "timeline" => (View::Gantt, Tab::Task),
                "board" => (View::Board, Tab::Task),
                _ => (View::Grid, Tab::Task),
            };
            app.view = view;
            app.tab = tab;
            if view == View::Tracking {
                app.show_critical = true;
            }
        }
        app
    }

    /// Use the remembered column layout unless the project file brings its own.
    pub fn apply_column_prefs(&mut self) {
        if self.proj.grid_order.is_empty() && self.proj.grid_hidden.is_empty() {
            self.proj.grid_order = self.prefs.grid_order.clone();
            self.proj.grid_hidden = self.prefs.grid_hidden.clone();
        }
    }

    /// Put a project file at the top of the recent files list.
    pub fn remember_recent(&mut self, path: &std::path::Path) {
        let p = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().to_string();
        self.prefs.recent.retain(|x| *x != p);
        self.prefs.recent.insert(0, p);
        self.prefs.recent.truncate(8);
        self.save_prefs();
    }

    /// Recent files that still exist.
    pub fn recent_files(&self) -> Vec<PathBuf> {
        self.prefs.recent.iter().map(PathBuf::from).filter(|p| p.exists()).collect()
    }

    /// Show a message with an Undo button.
    pub fn notify_undoable(&mut self, msg: String) {
        self.status = msg;
        self.offer_undo = true;
    }

    pub fn save_prefs(&self) {
        if self.shot.is_some() {
            return;
        }
        if let Some(p) = prefs_path() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(t) = serde_json::to_string_pretty(&self.prefs) {
                let _ = std::fs::write(p, t);
            }
        }
    }

    pub fn ppd(&self) -> f32 {
        ZOOMS[self.zoom.min(ZOOMS.len() - 1)]
    }

    /// The date at x = 0 of the gantt chart before scrolling.
    pub fn origin(&self) -> chrono::NaiveDateTime {
        (self.proj.start - Duration::days(21)).and_hms_opt(0, 0, 0).unwrap()
    }

    pub fn reset_view_for_project(&mut self) {
        self.scroll_y = 0.0;
        self.scroll_x = 21.0 * self.ppd() - 24.0;
        self.cal_month = self.proj.start;
        self.net_offset = vec2(20.0, 20.0);
        self.edit = None;
        self.drag = None;
        self.res_sel = None;
        if self.sel.iter().any(|&i| i >= self.proj.tasks.len()) {
            self.sel.clear();
        }
    }

    // ------------------------------------------------------------------
    // Change tracking
    // ------------------------------------------------------------------

    pub fn checkpoint(&mut self) {
        self.undo.push(self.proj.clone());
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn changed(&mut self) {
        self.proj.normalize_levels();
        self.proj.schedule();
        self.dirty = true;
        self.sel.retain(|&i| i < self.proj.tasks.len());
        if self.proj.cycle_warning {
            self.status = "Warning: some links form a loop; dates may be wrong.".into();
        }
    }

    /// Whether task `i` matches the search box (name, people or notes).
    pub fn task_matches(&self, i: usize) -> bool {
        let q = self.filter.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let t = &self.proj.tasks[i];
        t.name.to_lowercase().contains(&q) || self.proj.resource_names(t).to_lowercase().contains(&q) || t.notes.to_lowercase().contains(&q)
    }

    /// Colour of each task's top-level group, so a phase reads as one colour everywhere.
    pub fn phase_colors(&self) -> Vec<Color32> {
        let mut k = 0usize;
        let mut started = false;
        let top = self.proj.tasks.iter().map(|t| t.level).min().unwrap_or(1);
        self.proj
            .tasks
            .iter()
            .map(|t| {
                if t.level == top {
                    if started {
                        k += 1;
                    }
                    started = true;
                }
                phase(k)
            })
            .collect()
    }

    pub fn filtering(&self) -> bool {
        !self.filter.trim().is_empty()
    }

    pub fn visible_rows(&self) -> Vec<usize> {
        if self.filtering() {
            // matching tasks plus the summary tasks above them, so the outline still reads
            let n = self.proj.tasks.len();
            let parents = self.proj.parents();
            let mut keep = vec![false; n];
            for i in 0..n {
                if self.task_matches(i) {
                    keep[i] = true;
                    let mut j = parents[i];
                    while let Some(k) = j {
                        keep[k] = true;
                        j = parents[k];
                    }
                }
            }
            return (0..n).filter(|&i| keep[i]).collect();
        }
        let mut out = vec![];
        let mut hide_below: Option<u32> = None;
        for (i, t) in self.proj.tasks.iter().enumerate() {
            if let Some(l) = hide_below {
                if t.level > l {
                    continue;
                }
                hide_below = None;
            }
            out.push(i);
            if t.collapsed && i + 1 < self.proj.tasks.len() && self.proj.tasks[i + 1].level > t.level {
                hide_below = Some(t.level);
            }
        }
        out
    }

    pub fn primary(&self) -> Option<usize> {
        self.sel.first().copied().filter(|&i| i < self.proj.tasks.len())
    }

    pub fn col_title(&self, c: Col) -> String {
        match c {
            Col::Custom(k) => self.proj.custom_fields.get(k as usize).map(|f| f.name.clone()).unwrap_or_default(),
            _ => c.title().to_string(),
        }
    }

    pub fn custom_cols(&self) -> Vec<Col> {
        (0..self.proj.custom_fields.len().min(255)).map(|k| Col::Custom(k as u8)).collect()
    }

    pub fn col_width(&self, c: Col) -> f32 {
        *self.col_w.get(&c).unwrap_or(&c.width())
    }

    pub fn display_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.proj.name.clone())
    }

    // ------------------------------------------------------------------
    // Files
    // ------------------------------------------------------------------

    pub fn open_path(&mut self, path: PathBuf) {
        match crate::files::open_any(&path) {
            Ok(p) => {
                let n = p.tasks.len();
                let src = p.source.clone();
                self.proj = p;
                let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                self.path = if ext == crate::files::NATIVE_EXT || ext == "xml" || ext == "mpp" { Some(path.clone()) } else { None };
                self.apply_column_prefs();
                self.mpp_base = if ext == "mpp" { Some((path.clone(), self.proj.clone())) } else { None };
                if self.proj.name.is_empty() {
                    self.proj.name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                }
                self.dirty = false;
                self.undo.clear();
                self.redo.clear();
                self.sel = if n > 0 { vec![0] } else { vec![] };
                if !matches!(self.view, View::Grid | View::Board | View::Gantt | View::Tracking | View::TaskSheet) {
                    self.view = View::Grid;
                }
                self.grid_scroll_y = 0.0;
                self.grid_scroll_x = 0.0;
                self.board_scroll = 0.0;
                self.reset_view_for_project();
                // Widen the table so the file's own columns (e.g. "Planned % Complete") are visible.
                if !self.proj.custom_fields.is_empty() {
                    let cols = self.task_columns();
                    if let Some(last) = cols.iter().rposition(|c| matches!(c, Col::Custom(_))) {
                        let w: f32 = cols[..=last].iter().map(|c| self.col_width(*c)).sum();
                        self.table_w = self.table_w.max((w + 4.0).min(1100.0));
                    }
                }
                if self.path.is_some() {
                    self.remember_recent(&path);
                }
                let fname = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.status = if src.is_empty() {
                    format!("Opened {fname} ({n} tasks)")
                } else {
                    format!("Opened {fname} – {src} – {n} tasks")
                };
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message { title: "Couldn't open the file".into(), text: e });
            }
        }
    }

    pub fn save_to(&mut self, path: PathBuf) -> bool {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "mpp" {
            return self.save_mpp(path);
        }
        let res = if ext == "xml" {
            crate::files::save_xml(&self.proj, &path)
        } else {
            crate::files::save_native(&self.proj, &path)
        };
        match res {
            Ok(()) => {
                self.status = format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy());
                self.remember_recent(&path);
                self.path = Some(path);
                self.dirty = false;
                true
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message { title: "Couldn't save".into(), text: e });
                false
            }
        }
    }

    /// Save into a .mpp file by updating a copy of the .mpp file the project was opened from.
    fn save_mpp(&mut self, path: PathBuf) -> bool {
        let Some((src, base)) = self.mpp_base.clone() else {
            self.dialog = Some(Dialog::Message {
                title: "Can't save as .mpp".into(),
                text: "Only projects opened from a .mpp file can be saved as .mpp (the changes are written into that file). Save as PlanDeck or Project XML instead; Project XML opens in desktop project apps.".into(),
            });
            return false;
        };
        // Keep a copy of the original the first time it is overwritten.
        let mut backup_note = String::new();
        if path == src && path.exists() {
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let backup = path.with_file_name(format!("{stem} (backup).mpp"));
            if !backup.exists() && std::fs::copy(&path, &backup).is_ok() {
                backup_note = format!(" The original was kept as \"{}\".", backup.file_name().unwrap_or_default().to_string_lossy());
            }
        }
        match crate::mppwrite::write_mpp(&src, &path, &base, &self.proj) {
            Ok((t, r)) => {
                let what = match (t, r) {
                    (0, 0) => "no changes to write".to_string(),
                    (t, 0) => format!("{t} task{} updated", if t == 1 { "" } else { "s" }),
                    (t, r) => format!("{t} task{} and {r} {} updated", if t == 1 { "" } else { "s" }, if r == 1 { "person" } else { "people" }),
                };
                self.status = format!("Saved {} ({what}).{backup_note}", path.file_name().unwrap_or_default().to_string_lossy());
                self.mpp_base = Some((path.clone(), self.proj.clone()));
                self.remember_recent(&path);
                self.path = Some(path);
                self.dirty = false;
                true
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message { title: "Couldn't save as .mpp".into(), text: e });
                false
            }
        }
    }

    pub fn save(&mut self) -> bool {
        if let Some(p) = self.path.clone() {
            self.save_to(p)
        } else {
            self.save_as()
        }
    }

    pub fn save_as(&mut self) -> bool {
        // Offer the format the project was opened in first.
        let opened_ext = self.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let first = match opened_ext.as_str() {
            "mpp" if self.mpp_base.is_some() => "mpp",
            "xml" => "xml",
            _ => crate::files::NATIVE_EXT,
        };
        let stem = self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| sanitize(&self.proj.name));
        let name = format!("{stem}.{first}");
        let mut filters: Vec<(&str, &str)> = vec![];
        if self.mpp_base.is_some() {
            filters.push(("Microsoft Project file (.mpp)", "mpp"));
        }
        filters.push(("PlanDeck project", crate::files::NATIVE_EXT));
        filters.push(("Project XML (opens in desktop project apps)", "xml"));
        filters.sort_by_key(|f| f.1 != first);
        let mut dlg = rfd::FileDialog::new().set_title("Save Project As").set_file_name(&name);
        if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        for (label, ext) in &filters {
            dlg = dlg.add_filter(*label, &[*ext]);
        }
        if let Some(p) = dlg.save_file() {
            let p = if p.extension().is_none() { p.with_extension(first) } else { p };
            self.save_to(p)
        } else {
            false
        }
    }

    pub fn export(&mut self, xml: bool) {
        let ext = if xml { "xml" } else { "csv" };
        let name = format!("{}.{}", sanitize(&self.proj.name), ext);
        if let Some(p) = rfd::FileDialog::new()
            .set_title(if xml { "Export as Project XML" } else { "Export task list as CSV" })
            .set_file_name(&name)
            .add_filter(if xml { "Project XML" } else { "CSV" }, &[ext])
            .save_file()
        {
            let r = if xml { crate::files::save_xml(&self.proj, &p) } else { crate::files::save_csv(&self.proj, &p) };
            match r {
                Ok(()) => self.status = format!("Exported {}", p.file_name().unwrap_or_default().to_string_lossy()),
                Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't export".into(), text: e }),
            }
        }
    }

    fn pick_open(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Open Project")
            .add_filter("All project files", &["mpp", "xml", crate::files::NATIVE_EXT])
            .add_filter("Microsoft Project (.mpp)", &["mpp"])
            .add_filter("Project XML (.xml)", &["xml"])
            .add_filter("PlanDeck (.plandeck)", &[crate::files::NATIVE_EXT])
            .pick_file()
        {
            self.open_path(p);
        }
    }

    /// Run `a` now, or ask to save first if there are unsaved changes.
    fn guarded(&mut self, a: Action) {
        if self.dirty {
            self.dialog = Some(Dialog::ConfirmDiscard { then: a });
        } else {
            self.run_unguarded(a);
        }
    }

    pub fn run_unguarded(&mut self, a: Action) {
        match a {
            Action::New => {
                let mut p = Project::new_blank(self.today);
                p.schedule();
                self.proj = p;
                self.apply_column_prefs();
                self.path = None;
                self.mpp_base = None;
                self.dirty = false;
                self.undo.clear();
                self.redo.clear();
                self.sel.clear();
                if !matches!(self.view, View::Grid | View::Board | View::Gantt) {
                    self.view = View::Grid;
                }
                self.reset_view_for_project();
                self.status = "New project – type a task name in the first row to start".into();
            }
            Action::LoadSample => {
                self.proj = Project::sample(self.today);
                self.apply_column_prefs();
                self.path = None;
                self.mpp_base = None;
                self.dirty = false;
                self.undo.clear();
                self.redo.clear();
                self.sel = vec![0];
                self.reset_view_for_project();
            }
            Action::Open => self.pick_open(),
            Action::OpenPath(p) => self.open_path(p),
            Action::Quit => {
                self.allow_close = true;
            }
            Action::RestartToUpdate => match crate::update::relaunch(self.path.as_deref()) {
                Ok(()) => self.allow_close = true,
                Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't restart".into(), text: format!("{e}\n\nQuit PlanDeck and open it again to use the new version.") }),
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Actions
    // ------------------------------------------------------------------

    pub fn apply(&mut self, a: Action, ctx: &Context) {
        let n = self.proj.tasks.len();
        match a {
            Action::New | Action::Open | Action::OpenPath(_) | Action::LoadSample => self.guarded(a),
            Action::Quit => {
                if self.dirty {
                    self.dialog = Some(Dialog::ConfirmDiscard { then: Action::Quit });
                } else {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            Action::Save => {
                self.save();
            }
            Action::SaveAs => {
                self.save_as();
            }
            Action::ExportXml => self.export(true),
            Action::ExportCsv => self.export(false),
            Action::Undo => {
                if let Some(p) = self.undo.pop() {
                    let layout = (self.proj.grid_order.clone(), self.proj.grid_hidden.clone());
                    self.redo.push(std::mem::replace(&mut self.proj, p));
                    (self.proj.grid_order, self.proj.grid_hidden) = layout;
                    self.proj.schedule();
                    self.dirty = true;
                    self.sel.retain(|&i| i < self.proj.tasks.len());
                    self.status = "Undo".into();
                }
            }
            Action::Redo => {
                if let Some(p) = self.redo.pop() {
                    let layout = (self.proj.grid_order.clone(), self.proj.grid_hidden.clone());
                    self.undo.push(std::mem::replace(&mut self.proj, p));
                    (self.proj.grid_order, self.proj.grid_hidden) = layout;
                    self.proj.schedule();
                    self.dirty = true;
                    self.sel.retain(|&i| i < self.proj.tasks.len());
                    self.status = "Redo".into();
                }
            }
            Action::InsertTask | Action::InsertMilestone => {
                self.checkpoint();
                let at = self.primary().unwrap_or(n);
                let level = if at < n {
                    self.proj.tasks[at].level
                } else {
                    self.proj.tasks.last().map(|t| t.level).unwrap_or(1)
                };
                let uid = self.proj.alloc_uid();
                let ms = a == Action::InsertMilestone;
                let mut t = Task::new(uid, if ms { "<New Milestone>" } else { "<New Task>" }, if ms { 0 } else { DAY_MIN });
                t.level = level;
                t.milestone = ms;
                self.proj.tasks.insert(at, t);
                self.changed();
                self.sel = vec![at];
                self.view_tasks();
                self.start_edit(at, Col::Name);
            }
            Action::InsertSummary => {
                self.checkpoint();
                let mut rows = self.sel.clone();
                rows.sort();
                let at = rows.first().copied().unwrap_or(n);
                let level = if at < n { self.proj.tasks[at].level } else { 1 };
                if let Some(&last) = rows.last() {
                    let end = self.proj.subtree_end(last);
                    for i in at..end {
                        self.proj.tasks[i].level += 1;
                    }
                }
                let uid = self.proj.alloc_uid();
                let mut t = Task::new(uid, "<New Summary Task>", DAY_MIN);
                t.level = level;
                self.proj.tasks.insert(at, t);
                self.changed();
                self.sel = vec![at];
                self.view_tasks();
                self.start_edit(at, Col::Name);
            }
            Action::Delete => {
                if self.view == View::Resources {
                    self.apply(Action::DeleteResource, ctx);
                    return;
                }
                if self.sel.is_empty() {
                    return;
                }
                self.checkpoint();
                let rows = self.sel.clone();
                let cnt = rows.len();
                self.proj.delete_rows(&rows);
                let first = rows.iter().min().copied().unwrap_or(0);
                self.changed();
                self.sel = if self.proj.tasks.is_empty() { vec![] } else { vec![first.min(self.proj.tasks.len() - 1)] };
                self.notify_undoable(format!("Deleted {} task{}", cnt, if cnt == 1 { "" } else { "s" }));
            }
            Action::Indent | Action::Outdent => {
                let mut rows = self.sel.clone();
                rows.sort();
                if rows.is_empty() {
                    return;
                }
                self.checkpoint();
                let mut done_until = 0usize;
                for &r in &rows {
                    if r < done_until || r >= self.proj.tasks.len() {
                        continue;
                    }
                    let end = self.proj.subtree_end(r);
                    done_until = end;
                    if a == Action::Indent {
                        if r == 0 || self.proj.tasks[r - 1].level < self.proj.tasks[r].level {
                            continue;
                        }
                        for i in r..end {
                            self.proj.tasks[i].level += 1;
                        }
                    } else {
                        if self.proj.tasks[r].level <= 1 {
                            continue;
                        }
                        for i in r..end {
                            self.proj.tasks[i].level -= 1;
                        }
                    }
                }
                self.drop_parent_links();
                self.changed();
            }
            Action::Link => {
                let mut rows = self.sel.clone();
                rows.sort();
                if rows.len() < 2 {
                    self.status = "Select two or more tasks to link them (hold Shift or Cmd/Ctrl while clicking).".into();
                    return;
                }
                self.checkpoint();
                let mut made = 0;
                for w in rows.windows(2) {
                    let pu = self.proj.tasks[w[0]].uid;
                    let su = self.proj.tasks[w[1]].uid;
                    if self.proj.tasks[w[1]].preds.iter().any(|l| l.pred == pu) || self.proj.creates_cycle(pu, su) {
                        continue;
                    }
                    self.proj.tasks[w[1]].preds.push(crate::model::Link { pred: pu, kind: LinkType::FS, lag: 0 });
                    made += 1;
                }
                self.changed();
                self.status = format!("Linked {} pair{}", made, if made == 1 { "" } else { "s" });
            }
            Action::Unlink => {
                if self.sel.is_empty() {
                    return;
                }
                self.notify_undoable("Removed the links".into());
                self.checkpoint();
                let uids: Vec<u32> = self.sel.iter().map(|&i| self.proj.tasks[i].uid).collect();
                if uids.len() == 1 {
                    let u = uids[0];
                    for t in self.proj.tasks.iter_mut() {
                        if t.uid == u {
                            t.preds.clear();
                        } else {
                            t.preds.retain(|l| l.pred != u);
                        }
                    }
                } else {
                    for t in self.proj.tasks.iter_mut() {
                        if uids.contains(&t.uid) {
                            t.preds.retain(|l| !uids.contains(&l.pred));
                        }
                    }
                }
                self.changed();
            }
            Action::Percent(p) => {
                if self.sel.is_empty() {
                    return;
                }
                self.checkpoint();
                for &i in &self.sel.clone() {
                    let end = self.proj.subtree_end(i);
                    for j in i..end {
                        self.proj.tasks[j].percent = p;
                    }
                }
                self.changed();
            }
            Action::SetMode(m) => {
                if self.sel.is_empty() {
                    return;
                }
                self.checkpoint();
                for &i in &self.sel.clone() {
                    let t = &mut self.proj.tasks[i];
                    if t.summary {
                        continue;
                    }
                    if m == TaskMode::Manual && t.mode == TaskMode::Auto {
                        t.manual_start = Some(t.start);
                    }
                    t.mode = m;
                }
                self.changed();
            }
            Action::TaskInfo | Action::Notes => {
                if let Some(i) = self.primary() {
                    let mut st = crate::dialogs::TaskInfoState::from_task(&self.proj, i);
                    if a == Action::Notes {
                        st.tab = 4;
                    }
                    self.dialog = Some(Dialog::TaskInfo(st));
                } else {
                    self.status = "Select a task first.".into();
                }
            }
            Action::ScrollToTask => {
                if let Some(i) = self.primary() {
                    let t = &self.proj.tasks[i];
                    let x = ((t.start - self.origin()).num_minutes() as f32 / 1440.0) * self.ppd();
                    self.scroll_x = (x - 40.0).max(0.0);
                    if !matches!(self.view, View::Gantt | View::Tracking) {
                        self.view = View::Gantt;
                    }
                    self.pending_scroll_to = Some(i);
                }
            }
            Action::SetView(v) => {
                self.view = v;
                self.edit = None;
                if v == View::Tracking {
                    self.show_critical = true;
                }
            }
            Action::ZoomIn => self.zoom_keep_center(1),
            Action::ZoomOut => self.zoom_keep_center(-1),
            Action::ZoomEntire => {
                let s = self.proj.start_moment();
                let f = self.proj.finish_date();
                let days = ((f - s).num_minutes() as f32 / 1440.0).max(1.0) + 4.0;
                let want = self.gantt_w.max(200.0) / days;
                let mut z = 0;
                for (k, v) in ZOOMS.iter().enumerate() {
                    if *v <= want {
                        z = k;
                    }
                }
                self.zoom = z;
                let x = ((s - self.origin()).num_minutes() as f32 / 1440.0) * self.ppd();
                self.scroll_x = (x - 2.0 * self.ppd()).max(0.0);
            }
            Action::ProjectInfo => self.dialog = Some(Dialog::ProjectInfo(crate::dialogs::ProjectInfoState::from(&self.proj))),
            Action::WorkingTime => self.dialog = Some(Dialog::WorkingTime(crate::dialogs::WorkingTimeState::from(&self.proj))),
            Action::SetBaseline => {
                self.checkpoint();
                self.proj.set_baseline();
                self.dirty = true;
                self.show_baseline = true;
                self.status = "Baseline saved for all tasks".into();
            }
            Action::ClearBaseline => {
                self.checkpoint();
                for t in self.proj.tasks.iter_mut() {
                    t.baseline = None;
                }
                self.dirty = true;
                self.notify_undoable("Baseline cleared".into());
            }
            Action::AddResource => {
                self.checkpoint();
                let uid = self.proj.alloc_res_uid();
                let name = format!("Resource {}", self.proj.resources.len() + 1);
                self.proj.resources.push(Resource::new(uid, &name));
                self.dirty = true;
                self.view = View::Resources;
                let r = self.proj.resources.len() - 1;
                self.res_sel = Some(r);
                self.edit = Some(CellEdit { row: r, col: Col::Name, text: name, focused: false, resource: true, rcol: 1 });
            }
            Action::DeleteResource => {
                if let Some(r) = self.res_sel {
                    if r < self.proj.resources.len() {
                        self.checkpoint();
                        let uid = self.proj.resources[r].uid;
                        self.proj.resources.remove(r);
                        for t in self.proj.tasks.iter_mut() {
                            t.resources.retain(|u| *u != uid);
                        }
                        self.changed();
                        self.res_sel = if self.proj.resources.is_empty() { None } else { Some(r.min(self.proj.resources.len() - 1)) };
                        self.notify_undoable("Removed the person from the project".into());
                    }
                } else {
                    self.status = "Select a resource in the Resource Sheet first.".into();
                }
            }
            Action::ExpandAll | Action::CollapseAll => {
                let c = a == Action::CollapseAll;
                for t in self.proj.tasks.iter_mut() {
                    t.collapsed = c && t.summary;
                }
                if c {
                    self.sel.clear();
                }
            }
            Action::MoveUp | Action::MoveDown => self.move_block(a == Action::MoveUp),
            Action::About => self.dialog = Some(Dialog::About),
            Action::CheckForUpdates => {
                self.updater.check_now();
                self.status = "Checking for updates…".into();
            }
            Action::InstallUpdate => {
                if let Some(r) = self.updater.offered() {
                    self.updater.install(r);
                }
            }
            Action::RestartToUpdate => self.guarded(Action::RestartToUpdate),
            Action::SkipUpdate => {
                if let Some(r) = self.updater.offered() {
                    self.prefs.skip_version = r.version.clone();
                    self.save_prefs();
                    self.status = format!("PlanDeck {} won't be offered again. Settings → Check for updates finds it.", r.version);
                }
                self.updater.dismiss();
            }
            Action::DismissUpdate => self.updater.dismiss(),
            Action::OpenUpdatePage => {
                let page = self.updater.offered().map(|r| r.page).unwrap_or_else(|| crate::update::RELEASES_PAGE.to_string());
                crate::update::open_page(&page);
            }
            Action::ToggleAutoUpdate => {
                self.prefs.manual_updates = !self.prefs.manual_updates;
                self.save_prefs();
                self.status = if self.prefs.manual_updates { "PlanDeck will tell you about new versions instead of installing them." } else { "New versions will be installed in the background." }.into();
            }
            Action::MoveColumn(c, to) => self.move_grid_column(c, to),
            Action::ShowColumn(c, show) => self.show_grid_column(c, show),
            Action::ResetColumns => {
                self.table_order.clear();
                self.proj.grid_order.clear();
                self.proj.grid_hidden.clear();
                self.prefs.grid_order.clear();
                self.prefs.grid_hidden.clear();
                self.prefs.table_order.clear();
                self.save_prefs();
                self.status = "Columns are back in their original order.".into();
            }
            Action::AssignResources => {}
            Action::ToggleCritical => {
                self.show_critical = !self.show_critical;
                self.status = if self.show_critical { "Critical path highlighted" } else { "Critical path hidden" }.into();
            }
            Action::ToggleBaseline => {
                self.show_baseline = !self.show_baseline;
                if self.show_baseline && self.proj.tasks.iter().all(|t| t.baseline.is_none()) {
                    self.status = "No baseline yet – use Set baseline to save the current plan.".into();
                }
            }
            Action::ToggleSummaryCards => {
                self.prefs.hide_summary = !self.prefs.hide_summary;
                self.save_prefs();
            }
            Action::ToggleTimelineStrip => self.show_timeline = !self.show_timeline,
            Action::ToggleSidebar => {
                self.prefs.sidebar_collapsed = !self.prefs.sidebar_collapsed;
                self.save_prefs();
            }
            Action::SetTheme(m) => {
                self.prefs.theme = m;
                self.save_prefs();
                self.status = format!("Theme: {}", m.label());
            }
            Action::CommandPalette => {
                self.menu = None;
                self.palette = if self.palette.is_some() { None } else { Some(crate::modern::Palette::default()) };
            }
            Action::FocusSearch => self.focus_search = true,
            Action::GoToToday => match self.view {
                View::Calendar => self.cal_month = self.today,
                _ => {
                    if !matches!(self.view, View::Gantt | View::Tracking) {
                        self.view = View::Gantt;
                    }
                    let x = ((self.today.and_hms_opt(0, 0, 0).unwrap() - self.origin()).num_minutes() as f32 / 1440.0) * self.ppd();
                    self.scroll_x = (x - self.gantt_w / 3.0).max(0.0);
                }
            },
            Action::RevealTask(i) => {
                if i < self.proj.tasks.len() {
                    let parents = self.proj.parents();
                    let mut j = parents[i];
                    while let Some(k) = j {
                        self.proj.tasks[k].collapsed = false;
                        j = parents[k];
                    }
                    if !self.task_matches(i) {
                        self.filter.clear();
                    }
                    self.sel = vec![i];
                    self.anchor = Some(i);
                    self.pending_scroll_to = Some(i);
                    if !matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet | View::Board) {
                        self.view = View::Grid;
                    }
                    if matches!(self.view, View::Gantt | View::Tracking) {
                        let t = &self.proj.tasks[i];
                        let x = ((t.start - self.origin()).num_minutes() as f32 / 1440.0) * self.ppd();
                        if x < self.scroll_x || x > self.scroll_x + self.gantt_w - 60.0 {
                            self.scroll_x = (x - 80.0).max(0.0);
                        }
                    }
                }
            }
            Action::SelectAll => {
                if self.view != View::Resources {
                    self.sel = self.visible_rows();
                    self.anchor = self.sel.first().copied();
                }
            }
        }
    }

    fn view_tasks(&mut self) {
        if !matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet) {
            self.view = View::Grid;
        }
    }

    pub fn zoom_keep_center(&mut self, dir: i32) {
        let old = self.ppd();
        let center_days = (self.scroll_x + self.gantt_w / 2.0) / old;
        let nz = (self.zoom as i32 + dir).clamp(0, ZOOMS.len() as i32 - 1) as usize;
        self.zoom = nz;
        self.scroll_x = (center_days * self.ppd() - self.gantt_w / 2.0).max(0.0);
    }

    fn drop_parent_links(&mut self) {
        let parents = self.proj.parents();
        let n = self.proj.tasks.len();
        for i in 0..n {
            let mut anc = vec![];
            let mut j = parents[i];
            while let Some(k) = j {
                anc.push(self.proj.tasks[k].uid);
                j = parents[k];
            }
            let uid = self.proj.tasks[i].uid;
            let end = self.proj.subtree_end(i);
            let kids: Vec<u32> = (i + 1..end).map(|k| self.proj.tasks[k].uid).collect();
            self.proj.tasks[i].preds.retain(|l| !anc.contains(&l.pred) && !kids.contains(&l.pred) && l.pred != uid);
        }
    }

    fn move_block(&mut self, up: bool) {
        let Some(i) = self.primary() else { return };
        let lvl = self.proj.tasks[i].level;
        let end = self.proj.subtree_end(i);
        if up {
            let mut j = i;
            let mut found = None;
            while j > 0 {
                j -= 1;
                let l = self.proj.tasks[j].level;
                if l < lvl {
                    break;
                }
                if l == lvl {
                    found = Some(j);
                    break;
                }
            }
            let Some(p) = found else { return };
            self.checkpoint();
            let block: Vec<Task> = self.proj.tasks.drain(i..end).collect();
            for (k, t) in block.into_iter().enumerate() {
                self.proj.tasks.insert(p + k, t);
            }
            self.changed();
            self.sel = vec![p];
        } else {
            if end >= self.proj.tasks.len() || self.proj.tasks[end].level != lvl {
                return;
            }
            let next_end = self.proj.subtree_end(end);
            self.checkpoint();
            let block: Vec<Task> = self.proj.tasks.drain(i..end).collect();
            let len = block.len();
            let insert_at = next_end - len;
            for (k, t) in block.into_iter().enumerate() {
                self.proj.tasks.insert(insert_at + k, t);
            }
            self.changed();
            self.sel = vec![insert_at];
        }
    }

    pub fn start_edit(&mut self, row: usize, col: Col) {
        if !col.editable() {
            return;
        }
        let text = if row < self.proj.tasks.len() {
            let t = &self.proj.tasks[row];
            if t.summary && matches!(col, Col::Duration | Col::Finish | Col::Pct | Col::Start) {
                self.status = "Summary task values are calculated from their subtasks.".into();
                return;
            }
            self.cell_text(row, col)
        } else {
            if col != Col::Name {
                return;
            }
            String::new()
        };
        let text = if col == Col::Pct { text.trim_end_matches('%').to_string() } else { text };
        self.edit = Some(CellEdit { row, col, text, focused: false, resource: false, rcol: 0 });
    }

    pub fn cell_text(&self, row: usize, col: Col) -> String {
        let p = &self.proj;
        let t = &p.tasks[row];
        match col {
            Col::Id => (row + 1).to_string(),
            Col::Info | Col::Mode => String::new(),
            Col::Wbs => p.wbs_numbers()[row].clone(),
            Col::Name => t.name.clone(),
            Col::Duration => fmt_duration(t.duration),
            Col::Start => fmt_date(t.start),
            Col::Finish => fmt_date(t.finish),
            Col::Pred => p.pred_text(t),
            Col::Res => p.resource_names(t),
            Col::Pct => format!("{}%", t.percent),
            Col::Work => format!("{} hrs", fmt_num(p.rollup_cost_work()[row].1)),
            Col::Cost => money(p.rollup_cost_work()[row].0, &p.currency),
            Col::Slack => fmt_duration(t.slack.max(0)),
            Col::BStart => t.baseline.map(|b| fmt_date(b.0)).unwrap_or_else(|| "NA".into()),
            Col::BFinish => t.baseline.map(|b| fmt_date(b.1)).unwrap_or_else(|| "NA".into()),
            Col::Custom(k) => p.custom_value(row, k as usize).to_string(),
        }
    }

    /// Apply an edited cell value. Returns false when the value was rejected.
    pub fn commit_edit(&mut self, e: &CellEdit) -> bool {
        let n = self.proj.tasks.len();
        let text = e.text.trim().to_string();
        if e.row >= n {
            if e.col != Col::Name || text.is_empty() {
                return true;
            }
            self.checkpoint();
            let uid = self.proj.alloc_uid();
            let mut t = Task::new(uid, &text, DAY_MIN);
            t.level = self.proj.tasks.last().map(|l| if l.summary { l.level + 1 } else { l.level }).unwrap_or(1);
            self.proj.tasks.push(t);
            self.changed();
            self.sel = vec![n];
            return true;
        }
        let current = if e.col == Col::Pct { self.cell_text(e.row, e.col).trim_end_matches('%').to_string() } else { self.cell_text(e.row, e.col) };
        if text == current.trim() {
            return true;
        }
        let cal = self.proj.calendar();
        match e.col {
            Col::Name => {
                self.checkpoint();
                self.proj.tasks[e.row].name = text;
            }
            Col::Duration => match parse_duration(&text) {
                Some(d) if d >= 0 => {
                    self.checkpoint();
                    let t = &mut self.proj.tasks[e.row];
                    t.duration = d;
                    t.milestone = d == 0;
                }
                _ => {
                    self.status = format!("'{text}' isn't a valid duration. Try 3d, 2w, 4h or 1.5 days.");
                    return false;
                }
            },
            Col::Start => match parse_date(&text) {
                Some(d) => {
                    self.checkpoint();
                    let dt = d.and_hms_opt(8, 0, 0).unwrap();
                    let t = &mut self.proj.tasks[e.row];
                    if t.mode == TaskMode::Manual {
                        t.manual_start = Some(dt);
                    } else {
                        t.constraint = Some(dt);
                    }
                }
                None => {
                    self.status = format!("'{text}' isn't a date I can read. Try 2026-12-07 or 7 Dec 2026.");
                    return false;
                }
            },
            Col::Finish => match parse_date(&text) {
                Some(d) => {
                    let t = &self.proj.tasks[e.row];
                    let fin = cal.to_w(d.and_hms_opt(17, 0, 0).unwrap());
                    let st = cal.to_w(t.start);
                    if fin < st {
                        self.status = "The finish can't be before the start.".into();
                        return false;
                    }
                    self.checkpoint();
                    self.proj.tasks[e.row].duration = fin - st;
                }
                None => {
                    self.status = format!("'{text}' isn't a date I can read.");
                    return false;
                }
            },
            Col::Pred => match self.proj.parse_preds(e.row, &text) {
                Ok(l) => {
                    self.checkpoint();
                    self.proj.tasks[e.row].preds = l;
                }
                Err(m) => {
                    self.dialog = Some(Dialog::Message { title: "Predecessors".into(), text: m });
                    return false;
                }
            },
            Col::Res => {
                self.checkpoint();
                self.proj.set_resource_names(e.row, &text);
            }
            Col::Pct => match text.trim_end_matches('%').trim().parse::<f64>() {
                Ok(v) if (0.0..=100.0).contains(&v) => {
                    self.checkpoint();
                    self.proj.tasks[e.row].percent = v.round() as u8;
                }
                _ => {
                    self.status = "Enter a percentage between 0 and 100.".into();
                    return false;
                }
            },
            Col::Custom(k) => {
                let k = k as usize;
                let numeric = self.proj.custom_fields.get(k).map(|f| f.numeric).unwrap_or(false);
                let value = if numeric && !text.is_empty() {
                    match text.trim_end_matches('%').trim().replace(',', ".").parse::<f64>() {
                        Ok(v) => fmt_custom_number(v),
                        Err(_) => {
                            self.status = "This column holds numbers. Enter a number.".into();
                            return false;
                        }
                    }
                } else {
                    text
                };
                self.checkpoint();
                self.proj.set_custom_value(e.row, k, value);
            }
            _ => return true,
        }
        self.changed();
        true
    }
}

pub fn sanitize(s: &str) -> String {
    let s: String = s.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    if s.trim().is_empty() {
        "Project".into()
    } else {
        s.trim().to_string()
    }
}
