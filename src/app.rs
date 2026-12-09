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
    Workload,
    Network,
    Calendar,
    Assistant,
}

impl View {
    pub fn label(self) -> &'static str {
        match self {
            View::Grid => "GRID",
            View::Board => "BOARD",
            View::Gantt => "GANTT CHART",
            View::Tracking => "TRACKING GANTT",
            View::TaskSheet => "TASK SHEET",
            View::Resources => "RESOURCE SHEET",
            View::Workload => "WORKLOAD",
            View::Network => "NETWORK DIAGRAM",
            View::Calendar => "CALENDAR",
            View::Assistant => "ASSISTANT",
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

/// The file formats the File menu can export (not save): a plan stays the project it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Export {
    Xml,
    Csv,
    Ics,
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
    ExportIcs,
    /// Show a link that opens a copy of the plan in the browser version.
    ShareLink,
    /// Open the plan in a share link (the `#` part of the page's address).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    OpenSharedLink(String),
    Undo,
    Redo,
    /// Copy the selected tasks (and what is under them) into the app's clipboard.
    Copy,
    /// Copy the selected tasks, then remove them.
    Cut,
    /// Paste the copied tasks after the selection (or at the end).
    Paste,
    /// Copy the selected tasks and put the copies right after them.
    Duplicate,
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
    /// The browser version: tell about the desktop app and where to download it.
    GetDesktop,
    Quit,
    LoadSample,
    AssignResources,
    /// Move a Grid column to a new position among the movable columns.
    MoveColumn(crate::grid::GCol, usize),
    ShowColumn(crate::grid::GCol, bool),
    /// Make one Grid column wide enough for its header and the values it shows.
    AutoFitColumn(crate::grid::GCol),
    /// Make every visible Grid column wide enough for its contents.
    AutoFitColumns,
    ResetColumns,
    /// Sort the Grid by a column: descending, and whether to add it to the current sort.
    SortGrid(crate::grid::GCol, bool, bool),
    RemoveGridSort(crate::grid::GCol),
    ReverseGridSort(crate::grid::GCol),
    ClearGridSort,
    /// Clear the search box and the Grid's structured filters.
    ClearGridFilters,
    /// Clear the Grid's filter, sort and grouping.
    ResetGridView,
    /// Ask for a name, then keep the current Grid filters, sort and grouping.
    SaveGridView,
    ApplyGridView(usize),
    DeleteGridView(usize),
    ToggleCritical,
    ToggleBaseline,
    ToggleSummaryCards,
    /// Show or hide tasks that are 100% complete.
    ToggleDoneTasks,
    ToggleTimelineStrip,
    ToggleSidebar,
    SetTheme(crate::theme::ThemeMode),
    /// Turn auto save on with this interval in seconds.
    SetAutoSave(u32),
    /// The AutoSave switch: on (saving an untitled project first) or off.
    ToggleAutoSave,
    CommandPalette,
    /// Open one of the Grid's menus (from the command palette).
    OpenMenu(Menu),
    SelectAll,
    FocusSearch,
    GoToToday,
    /// Select a task, open its outline and bring it into view.
    RevealTask(usize),
    /// Start a new project from one of the example templates (welcome screen).
    LoadTemplate(&'static str),
    /// Leave the welcome screen for an empty plan and start typing the first task.
    StartBlank,
    /// Open the copy of unsaved work kept from last time.
    RestoreRecovery,
    DiscardRecovery,
    /// Simple mode (fewer tools, plain words) on or off.
    ToggleSimple,
    /// Text size of the whole window.
    SetScale(f32),
    /// Pick a timeline zoom level.
    SetZoom(usize),
    /// Make the second task (uid) come after the first (a finish-to-start link).
    LinkPair(u32, u32),
    /// Mark a task (row) as done.
    MarkDone(usize),
    /// Show the first-run tips again.
    ShowTips,
    /// Select a task and open its details.
    RevealTaskInfo(usize),
    /// Open the list of things that need attention.
    ShowAttention,
    CheckForUpdates,
    /// Download and install the new version that was offered.
    InstallUpdate,
    /// Quit and start the installed new version.
    RestartToUpdate,
    SkipUpdate,
    DismissUpdate,
    OpenUpdatePage,
    ToggleAutoUpdate,
    /// The odds of finishing on time.
    ShowForecast,
    /// Ways to get a late plan back on track.
    Rescue,
    /// Earlier versions of the plan.
    ShowHistory,
    CompareFile,
    MergeFile,
    StatusReport,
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
    /// Show or hide Grid columns (the button in the grid's top-left corner).
    Columns,
    /// The Grid's status, due, person and "show only" filters.
    Filter,
    /// The Grid's sort columns.
    Sort,
    /// How the Grid groups tasks.
    Group,
    /// Named Grid views.
    Views,
    /// Things that need attention, with fixes.
    Attention,
    /// Whose cards the Board shows.
    BoardPeople,
}

/// Whose cards the Board shows (a view filter, not saved in the project).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum BoardPeople {
    #[default]
    Everyone,
    /// Cards assigned to the resource with this UID.
    Person(u32),
    /// Cards nobody is assigned to.
    Nobody,
}

/// How the Grid groups its tasks.
#[derive(Clone, Copy, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum GridGroup {
    #[default]
    None,
    Phase,
    Person,
    Status,
}

impl GridGroup {
    pub fn label(self) -> &'static str {
        match self {
            GridGroup::None => "None",
            GridGroup::Phase => "Phase",
            GridGroup::Person => "Person",
            GridGroup::Status => "Status",
        }
    }
}

/// A task's progress bucket, used by the Grid's filter and grouping.
#[derive(Clone, Copy, PartialEq, Debug, Eq, serde::Serialize, serde::Deserialize)]
pub enum TaskProgress {
    NotStarted,
    InProgress,
    Done,
}

impl TaskProgress {
    pub fn label(self) -> &'static str {
        match self {
            TaskProgress::NotStarted => "Not started",
            TaskProgress::InProgress => "In progress",
            TaskProgress::Done => "Done",
        }
    }
}

/// A due-date range for the Grid's filter.
#[derive(Clone, Copy, PartialEq, Debug, Eq, serde::Serialize, serde::Deserialize)]
pub enum DueRange {
    Overdue,
    Today,
    Week,
    Month,
}

impl DueRange {
    pub fn label(self) -> &'static str {
        match self {
            DueRange::Overdue => "Overdue",
            DueRange::Today => "Due today",
            DueRange::Week => "Due this week",
            DueRange::Month => "Due in 30 days",
        }
    }
}

/// Who a task is assigned to, for the Grid's person filter.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum PersonPick {
    /// Tasks nobody is assigned to.
    Nobody,
    /// Tasks assigned to this person (by name, so a view travels between plans).
    Person(String),
}

impl PersonPick {
    pub fn label(&self) -> String {
        match self {
            PersonPick::Nobody => "No one assigned".into(),
            PersonPick::Person(name) => name.clone(),
        }
    }
}

/// Conditions that narrow the Grid without changing the plan.
#[derive(Clone, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct GridFilter {
    #[serde(default)]
    pub status: Option<TaskProgress>,
    #[serde(default)]
    pub due: Option<DueRange>,
    #[serde(default)]
    pub person: Option<PersonPick>,
    /// Only tasks on the critical path.
    #[serde(default)]
    pub critical: bool,
    /// Only milestones.
    #[serde(default)]
    pub milestone: bool,
    /// Only tasks with notes.
    #[serde(default)]
    pub notes: bool,
}

impl GridFilter {
    pub fn is_empty(&self) -> bool {
        self.status.is_none() && self.due.is_none() && self.person.is_none() && !self.critical && !self.milestone && !self.notes
    }
}

/// One column of the Grid's sort order.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct GridSort {
    /// A column key, e.g. "finish" or "custom:Cost code" (see `GCol::key`).
    pub col: String,
    #[serde(default)]
    pub desc: bool,
}

/// A named Grid view: the filters, sort and grouping to come back to.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct SavedView {
    pub name: String,
    /// The search box text.
    #[serde(default)]
    pub filter: String,
    #[serde(default)]
    pub grid_filter: GridFilter,
    #[serde(default)]
    pub sort: Vec<GridSort>,
    #[serde(default)]
    pub group: GridGroup,
}

/// Settings kept between sessions (column layout).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub grid_order: Vec<String>,
    #[serde(default)]
    pub grid_hidden: Vec<String>,
    /// Widths the person set for Grid columns, by column key (`GCol::key`).
    #[serde(default)]
    pub grid_widths: std::collections::HashMap<String, f32>,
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
    /// Hide tasks that are 100% complete in the task views (a view filter, not saved in the project).
    #[serde(default)]
    pub hide_done: bool,
    /// The Grid's columns to sort by, in order (first is the main sort).
    #[serde(default)]
    pub grid_sort: Vec<GridSort>,
    /// How the Grid groups tasks.
    #[serde(default)]
    pub grid_group: GridGroup,
    /// Named Grid views the person saved.
    #[serde(default)]
    pub saved_views: Vec<SavedView>,
    /// Save the open project automatically while it has unsaved changes.
    #[serde(default = "yes")]
    pub autosave: bool,
    /// How long after a change auto save runs, in seconds (0 = the default of 1 second).
    #[serde(default)]
    pub autosave_seconds: u32,
    /// Simple mode: fewer tools and everyday words.
    #[serde(default = "yes")]
    pub simple: bool,
    /// Text size of the whole window (1.0 = normal).
    #[serde(default = "one")]
    pub ui_scale: f32,
    /// The first-run tips have been shown.
    #[serde(default)]
    pub tips_done: bool,
    /// The browser version has suggested the desktop app once.
    #[serde(default)]
    pub desktop_offered: bool,
    /// Only tell about new versions instead of installing them in the background.
    #[serde(default)]
    pub manual_updates: bool,
    /// A version the person chose to skip; it isn't offered again.
    #[serde(default)]
    pub skip_version: String,
    /// The assistant's model (`--model`); empty keeps Claude Code's own setting.
    #[serde(default)]
    pub ai_model: String,
    /// The assistant's effort level (`--effort`); empty keeps Claude Code's own setting.
    #[serde(default)]
    pub ai_effort: String,
}

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            grid_order: vec![],
            grid_hidden: vec![],
            grid_widths: Default::default(),
            table_order: vec![],
            recent: vec![],
            theme: Default::default(),
            sidebar_collapsed: false,
            hide_summary: false,
            hide_done: false,
            grid_sort: vec![],
            grid_group: GridGroup::None,
            saved_views: vec![],
            autosave: true,
            autosave_seconds: 0,
            simple: true,
            ui_scale: 1.0,
            tips_done: false,
            desktop_offered: false,
            manual_updates: false,
            skip_version: String::new(),
            ai_model: String::new(),
            ai_effort: String::new(),
        }
    }
}

impl Prefs {
    /// Auto save is on. Never in the browser, where saving downloads a new copy of the file
    /// each time (and the setting isn't shown there).
    pub fn autosaves(&self) -> bool {
        self.autosave && !ON_WEB
    }

    /// The auto save interval in seconds.
    pub fn autosave_every(&self) -> u32 {
        if self.autosave_seconds == 0 { 1 } else { self.autosave_seconds }
    }

    /// How often auto save runs, in words ("after every change", "every 5 minutes").
    pub fn autosave_when(&self) -> String {
        match self.autosave_every() {
            s if s < 60 => "after every change".into(),
            s => format!("every {} minutes", s / 60),
        }
    }
}

pub fn prefs_path() -> Option<PathBuf> {
    // the browser build keeps its settings in the browser's storage
    if cfg!(target_arch = "wasm32") {
        return Some(PathBuf::from("/plandeck-data/settings.json"));
    }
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
    /// Tasks copied or cut in this plan or another, waiting to be pasted.
    pub task_clip: Option<crate::model::TaskClip>,
    pub res_sel: Option<usize>,
    pub edit: Option<CellEdit>,
    pub zoom: usize,
    pub table_w: f32,
    pub scroll_y: f32,
    pub scroll_x: f32,
    pub res_scroll_y: f32,
    /// Where the Workload view is scrolled to (weeks sideways, people up and down).
    pub work_scroll_x: f32,
    pub work_scroll_y: f32,
    /// Horizontal scroll that brings this week into view (set while drawing Workload).
    pub work_today_scroll: f32,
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
    /// When `today` was last checked (egui time), so it moves on past midnight.
    pub today_at: f64,
    pub menu: Option<(Menu, Pos2)>,
    pub grid_scroll_y: f32,
    pub grid_scroll_x: f32,
    pub board_scroll: f32,
    /// How far the board is scrolled sideways (on a phone its columns don't all fit).
    pub board_scroll_x: f32,
    /// The screen is phone-sized: the sidebar becomes a drawer and the bars get smaller.
    pub compact: bool,
    /// The sidebar drawer is open (compact layout only).
    pub drawer_open: bool,
    /// How wide the toolbar's buttons were last frame, for scrolling it sideways when the
    /// screen is narrower.
    pub toolbar_need: f32,
    /// How far the start screen is scrolled.
    pub welcome_scroll: f32,
    /// Where a finger drag scrolls the view instead of pressing on it (the view's card).
    pub touch_area: Rect,
    pub touch: crate::touch::TouchScroll,
    pub board_drag: Option<usize>,
    pub board_people: BoardPeople,
    pub col_drag: Option<crate::grid::GCol>,
    /// The .mpp file the project came from and the project as it was read; saving back to
    /// .mpp updates a copy of that file with the changes.
    pub mpp_base: Option<(PathBuf, Project)>,
    /// The fingerprint of that file when it was read, to tell whether it changed since.
    pub mpp_base_print: Option<u64>,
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
    /// The Grid's status, due, person and other filters. Kept for this session; saved views keep
    /// them for next time, so opening another plan never arrives already filtered.
    pub grid_filter: GridFilter,
    /// Grid groups the person folded shut (keys from `grid_rows`).
    pub grid_groups_closed: std::collections::HashSet<String>,
    pub focus_search: bool,
    pub palette: Option<crate::modern::Palette>,
    /// Whether the dark theme is currently applied (None before the first frame).
    pub dark_applied: Option<bool>,
    /// When (in egui time) the project last went from saved to having unsaved changes.
    pub dirty_since: Option<f64>,
    /// The welcome screen was left for an empty plan.
    pub welcome_hidden: bool,
    pub confetti: Option<crate::easy::Confetti>,
    /// Which first-run tip is showing.
    pub tip_step: usize,
    /// Where some controls were drawn this frame (for the tips to point at).
    pub anchors: std::collections::HashMap<&'static str, Rect>,
    /// The name of the plan in the copy of unsaved work from last time.
    pub recovery_name: Option<String>,
    /// That copy (offered until it is picked up or thrown away; nothing writes over it).
    pub recovery_pending: Option<PathBuf>,
    /// Where this plan's own copy of unsaved work goes, once one is written.
    pub recovery_slot: Option<PathBuf>,
    /// When the copy of unsaved work was last written (egui time).
    pub recovery_at: f64,
    /// When a bug last stopped a frame (egui time); see `PlanApp::after_bug`.
    pub bug_at: Option<f64>,
    /// Makes the next frame panic, to test what happens after a bug.
    #[cfg(test)]
    pub bug_next_frame: bool,
    pub updater: crate::update::Updater,
    pub assistant: crate::assistant::Assistant,
}

/// The browser build (no Assistant, no time machine: it can't run programs or keep files).
pub const ON_WEB: bool = cfg!(target_arch = "wasm32");

/// The browser's file chooser shows these.
#[cfg(target_arch = "wasm32")]
pub const PLAN_FILES: &str = ".mpp,.mpt,.mpx,.xml,.csv,.tsv,.plandeck";

/// The formats a project can be saved in, with their names in the save dialogs.
pub const SAVE_FORMATS: [(&str, &str); 5] = [
    ("Microsoft Project file (.mpp)", "mpp"),
    ("PlanDeck project", crate::files::NATIVE_EXT),
    ("Project XML (opens in desktop project apps)", "xml"),
    ("Microsoft Project template (.mpt)", "mpt"),
    ("MPX (Project 98 and earlier)", "mpx"),
];

pub const ZOOMS: [f32; 8] = [1.5, 3.0, 6.0, 10.0, 16.0, 24.0, 36.0, 56.0];

impl PlanApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>, shot: Option<PathBuf>) -> PlanApp {
        let ctx = &cc.egui_ctx;
        #[cfg(target_arch = "wasm32")]
        crate::storage::init(ctx);
        crate::modern::install_fonts(ctx);
        #[cfg(target_os = "macos")]
        crate::macos_open::set_context(ctx);
        crate::theme::apply(ctx, false);
        let today = chrono::Local::now().date_naive();
        // Start on a blank project, like Microsoft Project. The screenshot and dialog-check
        // modes use the sample project so there is something to look at.
        let demo = (shot.is_some() && std::env::var_os("PLANDECK_WELCOME").is_none()) || std::env::var_os("PLANDECK_DIALOG").is_some();
        let proj = if demo {
            Project::sample(today)
        } else {
            let mut p = Project::new_blank(today);
            p.schedule();
            p
        };
        let mut app = PlanApp {
            proj,
            path: None,
            dirty: false,
            undo: vec![],
            redo: vec![],
            view: View::Grid,
            tab: Tab::Task,
            sel: vec![],
            anchor: None,
            task_clip: None,
            res_sel: None,
            edit: None,
            zoom: 5,
            table_w: 760.0,
            scroll_y: 0.0,
            scroll_x: 0.0,
            res_scroll_y: 0.0,
            work_scroll_x: 0.0,
            work_scroll_y: 0.0,
            work_today_scroll: 0.0,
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
            today_at: 0.0,
            menu: None,
            grid_scroll_y: 0.0,
            grid_scroll_x: 0.0,
            board_scroll: 0.0,
            board_scroll_x: 0.0,
            compact: false,
            drawer_open: false,
            toolbar_need: 0.0,
            welcome_scroll: 0.0,
            touch_area: Rect::NOTHING,
            touch: Default::default(),
            board_drag: None,
            board_people: BoardPeople::Everyone,
            col_drag: None,
            mpp_base: None,
            mpp_base_print: None,
            prefs: Prefs::default(),
            table_order: vec![],
            table_col_drag: None,
            toast_text: "Ready".into(),
            toast_at: 0.0,
            toast_undo: false,
            offer_undo: false,
            filter: String::new(),
            grid_filter: GridFilter::default(),
            grid_groups_closed: Default::default(),
            focus_search: false,
            palette: None,
            dark_applied: None,
            dirty_since: None,
            welcome_hidden: false,
            confetti: None,
            tip_step: 0,
            anchors: Default::default(),
            recovery_name: None,
            recovery_pending: None,
            recovery_slot: None,
            recovery_at: 0.0,
            bug_at: None,
            #[cfg(test)]
            bug_next_frame: false,
            updater: crate::update::Updater::inert(ctx),
            assistant: Default::default(),
        };
        if demo {
            app.sel = vec![6];
        }
        app.prefs = prefs_path().and_then(|p| crate::storage::read(&p).ok()).and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        // No update checks while taking screenshots.
        if app.shot.is_none() {
            app.updater = crate::update::Updater::start(ctx, !app.prefs.manual_updates, app.prefs.skip_version.clone());
        }
        app.table_order = app.prefs.table_order.clone();
        // PLANDECK_SIMPLE=0/1 overrides Simple mode (used for checking both looks)
        if let Ok(v) = std::env::var("PLANDECK_SIMPLE") {
            app.prefs.simple = v != "0";
        }
        if !demo {
            app.find_recovery();
        }
        app.apply_column_prefs();
        app.reset_view_for_project();
        if let Some(p) = open {
            match p.to_str().filter(|s| crate::share::is_share_link(s)) {
                Some(link) => app.open_shared(link),
                None => app.open_path(p),
            }
        }
        // The page was opened from a share link: show its plan instead of the welcome screen.
        #[cfg(target_arch = "wasm32")]
        if let Some(h) = crate::storage::page_hash().filter(|h| crate::share::is_share_link(h)) {
            app.open_shared(&h);
        }
        // The first time the browser version opens on a computer, suggest the desktop app (once).
        // Not over a plan someone shared: they came to see it.
        if ON_WEB && !app.prefs.desktop_offered && app.shot.is_none() && app.dialog.is_none() && app.proj.tasks.is_empty() && crate::storage::desktop_os().is_some() {
            app.prefs.desktop_offered = true;
            app.save_prefs();
            app.dialog = Some(Dialog::GetDesktop);
        }
        // Optional start-up view (used for checking the other views).
        if let Ok(v) = std::env::var("PLANDECK_VIEW") {
            let (view, tab) = match v.as_str() {
                "tracking" => (View::Tracking, Tab::View),
                "sheet" => (View::TaskSheet, Tab::View),
                "resources" => (View::Resources, Tab::Resource),
                "workload" => (View::Workload, Tab::Resource),
                "network" => (View::Network, Tab::View),
                "calendar" => (View::Calendar, Tab::View),
                "project" => (View::Gantt, Tab::Project),
                "gantt" | "timeline" => (View::Gantt, Tab::Task),
                "board" => (View::Board, Tab::Task),
                "assistant" => (View::Assistant, Tab::Task),
                _ => (View::Grid, Tab::Task),
            };
            app.view = view;
            app.tab = tab;
            if view == View::Tracking {
                app.show_critical = true;
            }
        }
        // Optional start-up dialog (used for checking dialogs): "task:ROW:TAB", "worktime", "projinfo".
        if let Ok(v) = std::env::var("PLANDECK_DIALOG") {
            let parts: Vec<&str> = v.split(':').collect();
            match parts[0] {
                "task" if !app.proj.tasks.is_empty() => {
                    let row = parts.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0).min(app.proj.tasks.len() - 1);
                    let mut st = crate::dialogs::TaskInfoState::from_task(&app.proj, row);
                    st.tab = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
                    app.dialog = Some(crate::dialogs::Dialog::TaskInfo(st));
                }
                "worktime" => app.dialog = Some(crate::dialogs::Dialog::WorkingTime(crate::dialogs::WorkingTimeState::from(&app.proj))),
                "projinfo" => app.dialog = Some(crate::dialogs::Dialog::ProjectInfo(crate::dialogs::ProjectInfoState::from(&app.proj))),
                "about" => app.dialog = Some(crate::dialogs::Dialog::About),
                "desktop" => app.dialog = Some(crate::dialogs::Dialog::GetDesktop),
                "confirm" => app.dialog = Some(crate::dialogs::Dialog::ConfirmDiscard { then: Action::New, why: None }),
                "forecast" => app.open_forecast(&cc.egui_ctx),
                "rescue" => app.open_rescue(&cc.egui_ctx),
                "report" => app.open_report(),
                "share" => app.share_link(),
                "history" => app.open_history(),
                "compare" => app.compare_with(PathBuf::from(parts[1..].join(":"))),
                "merge" => app.open_merge(Some(PathBuf::from(parts[1..].join(":")))),
                "message" => app.dialog = Some(crate::dialogs::Dialog::Message { title: "Couldn't open the file".into(), text: "The file isn't a Microsoft Project file I can read. It may be damaged or from a newer version.".into() }),
                _ => {}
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
        // a browser can't open a file again by its name
        if cfg!(target_arch = "wasm32") {
            return;
        }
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
                crate::storage::create_dir_all(dir);
            }
            if let Ok(t) = serde_json::to_string_pretty(&self.prefs) {
                let _ = crate::storage::write_replacing(&p, t.as_bytes());
            }
        }
    }

    /// Turn auto save on or off. Like Microsoft Project, turning it on for a project that has
    /// never been saved asks where to save it first, and stays off if that is cancelled.
    pub fn set_autosave(&mut self, on: bool) {
        if on && self.path.is_none() && !self.save_as() {
            self.status = "Auto save needs the project saved to a file first".into();
            return;
        }
        self.prefs.autosave = on;
        self.save_prefs();
        self.status = if on { format!("Auto save is on – saving {}", self.prefs.autosave_when()) } else { "Auto save is off".into() };
    }

    pub fn ppd(&self) -> f32 {
        ZOOMS[self.zoom.min(ZOOMS.len() - 1)]
    }

    /// The date at x = 0 of the gantt chart before scrolling: three weeks before the project
    /// start, or before an earlier task (actual starts, manual dates, baselines) or today.
    pub fn origin(&self) -> chrono::NaiveDateTime {
        let first = self.proj.tasks.iter().map(|t| t.baseline.map_or(t.start, |b| b.0.min(t.start)).date()).min();
        let first = first.map_or(self.proj.start, |d| d.min(self.proj.start)).min(self.today);
        (first - Duration::days(21)).and_hms_opt(0, 0, 0).unwrap()
    }

    pub fn reset_view_for_project(&mut self) {
        self.scroll_y = 0.0;
        self.scroll_x = ((self.proj.start.and_hms_opt(0, 0, 0).unwrap() - self.origin()).num_minutes() as f32 / 1440.0 * self.ppd() - 24.0).max(0.0);
        self.cal_month = self.proj.start;
        self.net_offset = vec2(20.0, 20.0);
        self.edit = None;
        self.task_list_replaced();
        self.res_sel = None;
        self.board_people = BoardPeople::Everyone;
        self.grid_groups_closed.clear();
        self.grid_scroll_y = 0.0;
        if self.sel.iter().any(|&i| i >= self.proj.tasks.len()) {
            self.sel.clear();
        }
        // an open dialog (Task Information, Merge…) still holds the old plan's tasks, matched by
        // IDs that repeat across files
        self.dialog = None;
        self.assistant_plan_replaced();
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

    /// The task list was swapped for another (undo, redo): a drag in progress still holds a
    /// row of the old one, so it stops.
    pub fn task_list_replaced(&mut self) {
        self.drag = None;
        self.board_drag = None;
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
        crate::grid::task_matches_text(&self.proj, i, &self.filter)
    }

    /// Colour of each task's top-level group, so a phase reads as one colour everywhere.
    pub fn phase_colors(&self) -> Vec<Color32> {
        crate::grid::phase_colors_for(&self.proj)
    }

    pub fn filtering(&self) -> bool {
        !self.filter.trim().is_empty()
    }

    /// The Board's people filter, or Everyone once the chosen person has been removed.
    pub fn board_people(&self) -> BoardPeople {
        match self.board_people {
            BoardPeople::Person(u) if !self.proj.resources.iter().any(|r| r.uid == u) => BoardPeople::Everyone,
            f => f,
        }
    }

    /// Whether task `i` passes the Board's people filter.
    pub fn board_person_matches(&self, i: usize) -> bool {
        let t = &self.proj.tasks[i];
        match self.board_people() {
            BoardPeople::Everyone => true,
            BoardPeople::Person(u) => t.assignments.iter().any(|a| a.res == u),
            BoardPeople::Nobody => t.assignments.is_empty(),
        }
    }

    /// Whether task `i` is complete and the "hide completed tasks" option hides it.
    pub fn done_hidden(&self, i: usize) -> bool {
        self.prefs.hide_done && self.proj.tasks[i].percent >= 100
    }

    /// How many tasks the "hide completed tasks" option is hiding right now.
    pub fn hidden_done_count(&self) -> usize {
        if !self.prefs.hide_done {
            return 0;
        }
        self.proj.tasks.iter().filter(|t| !t.summary && t.percent >= 100).count()
    }

    pub fn visible_rows(&self) -> Vec<usize> {
        crate::grid::visible_task_rows(&self.proj, &self.filter, &self.grid_filter, self.prefs.hide_done, self.today)
    }

    pub fn primary(&self) -> Option<usize> {
        self.sel.first().copied().filter(|&i| i < self.proj.tasks.len())
    }

    pub fn col_title(&self, c: Col) -> String {
        if self.prefs.simple {
            let plain = match c {
                Col::Name => "Task",
                Col::Duration => "Length",
                Col::Pred => "Comes after",
                Col::Res => "Who",
                Col::Slack => "Wiggle room",
                Col::Pct => "Done",
                _ => "",
            };
            if !plain.is_empty() {
                return plain.into();
            }
        }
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
        // taken before reading: a change in between then shows as one when saving
        let mpp = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mpp") || e.eq_ignore_ascii_case("mpt"));
        let print = if mpp { crate::files::file_fingerprint(&path) } else { None };
        match crate::files::open_any(&path) {
            Ok(p) => {
                let n = p.tasks.len();
                let src = p.source.clone();
                self.proj = p;
                let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                // a template (.mpt) opens as a new, untitled project based on it, as in Project
                let template = ext == "mpt";
                self.path = if ext == crate::files::NATIVE_EXT || ext == "xml" || ext == "mpp" || ext == "mpx" { Some(path.clone()) } else { None };
                self.apply_column_prefs();
                self.mpp_base = if ext == "mpp" || template { Some((path.clone(), self.proj.clone())) } else { None };
                self.mpp_base_print = print;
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
                if self.path.is_some() || template {
                    self.remember_recent(&path);
                }
                let fname = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.status = if template {
                    format!("New project from the template {fname} ({n} tasks)")
                } else if src.is_empty() {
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
        if ext == "mpp" || ext == "mpt" {
            return self.save_mpp(path);
        }
        // a CSV or calendar name gets that export; it keeps only part of the plan, so the plan
        // itself stays unsaved and keeps its own file
        if ext == "csv" || ext == "ics" {
            let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
            match crate::files::save_any(&self.proj, &path, None) {
                Ok(_) => self.status = format!("Exported {name}. The plan itself isn't saved: CSV and calendar files keep only part of it."),
                Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't save".into(), text: e }),
            }
            return false;
        }
        let res = if ext == "xml" {
            crate::files::save_xml(&self.proj, &path)
        } else if ext == "mpx" {
            crate::files::save_mpx(&self.proj, &path)
        } else {
            crate::files::save_native(&self.proj, &path)
        };
        match res {
            Ok(()) => {
                self.status = format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy());
                self.clear_recovery();
                self.remember_recent(&path);
                self.keep_version(&path);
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

    /// Save as .mpp (or a .mpt template, which is the same format). A project opened from a
    /// .mpp file is written into a copy of that file: in place when only values changed,
    /// otherwise rebuilt from it so what PlanDeck doesn't show (views, custom fields, settings)
    /// carries over. Any other project is written as a new Project 2010 file.
    fn save_mpp(&mut self, path: PathBuf) -> bool {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        // Keep a copy of the original the first time it is overwritten (in the browser, saving
        // downloads a new file and the original stays as it was).
        let mut backup_note = String::new();
        if cfg!(not(target_arch = "wasm32")) && path.exists() && self.mpp_base.as_ref().is_some_and(|(src, _)| *src == path) {
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let backup = path.with_file_name(format!("{stem} (backup).{ext}"));
            if !backup.exists() && std::fs::copy(&path, &backup).is_ok() {
                backup_note = format!(" The original was kept as \"{}\".", backup.file_name().unwrap_or_default().to_string_lossy());
            }
        }
        let base = self.mpp_base.clone().filter(|(src, _)| crate::storage::exists(src));
        let result = crate::files::save_mpp(&self.proj, &path, base.as_ref().map(|(src, b)| (src.as_path(), b, self.mpp_base_print)));
        match result {
            Ok(what) => {
                self.status = format!("Saved {} ({what}).{backup_note}", path.file_name().unwrap_or_default().to_string_lossy());
                self.mpp_base = Some((path.clone(), self.proj.clone()));
                self.mpp_base_print = crate::files::file_fingerprint(&path);
                self.clear_recovery();
                self.remember_recent(&path);
                self.keep_version(&path);
                self.path = Some(path);
                self.dirty = false;
                true
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message { title: format!("Couldn't save as .{ext}"), text: e });
                false
            }
        }
    }

    /// Keep a copy of the plan just saved, for the time machine (in the background).
    fn keep_version(&self, path: &std::path::Path) {
        if ON_WEB {
            return;
        }
        let (path, p) = (path.to_path_buf(), self.proj.clone());
        std::thread::spawn(move || {
            let _ = crate::history::record(&path, &p);
        });
    }

    pub fn save(&mut self) -> bool {
        if let Some(p) = self.path.clone() {
            self.save_to(p)
        } else {
            self.save_as()
        }
    }

    /// The file name and format "Save as" offers first: the format the project was opened in.
    pub fn save_as_default(&self) -> (String, &'static str) {
        let opened_ext = self.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let first = match opened_ext.as_str() {
            "mpp" => "mpp",
            "mpt" => "mpt",
            "mpx" => "mpx",
            "xml" => "xml",
            _ if self.mpp_base.is_some() => "mpp",
            _ => crate::files::NATIVE_EXT,
        };
        let stem = self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| sanitize(&self.proj.name));
        (stem, first)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_as(&mut self) -> bool {
        let (stem, first) = self.save_as_default();
        let name = format!("{stem}.{first}");
        let mut filters: Vec<(&str, &str)> = SAVE_FORMATS.to_vec();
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

    /// In the browser, "Save as" asks for a name and a format in the app and downloads the file.
    /// Returns false: the project is saved only once that question is answered.
    #[cfg(target_arch = "wasm32")]
    pub fn save_as(&mut self) -> bool {
        let (name, ext) = self.save_as_default();
        self.dialog = Some(Dialog::SaveAs { name, ext, then: None });
        false
    }

    pub fn export(&mut self, kind: Export) {
        let ext = match kind {
            Export::Xml => "xml",
            Export::Csv => "csv",
            Export::Ics => "ics",
        };
        let name = format!("{}.{}", sanitize(&self.proj.name), ext);
        #[cfg(not(target_arch = "wasm32"))]
        let Some(p) = ({
            let (title, filter) = match kind {
                Export::Xml => ("Export as Project XML", "Project XML"),
                Export::Csv => ("Export task list as CSV", "CSV"),
                Export::Ics => ("Export tasks and milestones as a calendar", "iCalendar"),
            };
            rfd::FileDialog::new()
                .set_title(title)
                .set_file_name(&name)
                .add_filter(filter, &[ext])
                .save_file()
        }) else {
            return;
        };
        // the browser downloads the file
        #[cfg(target_arch = "wasm32")]
        let p = PathBuf::from(&name);
        let r = match kind {
            Export::Xml => crate::files::save_xml(&self.proj, &p),
            Export::Csv => crate::files::save_csv(&self.proj, &p),
            Export::Ics => crate::files::save_ics(&self.proj, &p),
        };
        match r {
            Ok(()) => self.status = format!("Exported {}", p.file_name().unwrap_or_default().to_string_lossy()),
            Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't export".into(), text: e }),
        }
    }

    /// Make a link that opens a copy of the plan in the browser version, and show it.
    pub fn share_link(&mut self) {
        match crate::share::link(&self.proj, &crate::share::web_base()) {
            Ok(link) => self.dialog = Some(Dialog::ShareLink { link, copied: false }),
            Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't make a link".into(), text: e }),
        }
    }

    /// Open the plan in a share link as a new, untitled plan.
    pub fn open_shared(&mut self, link: &str) {
        match crate::share::open(link) {
            Ok(p) => {
                let n = p.tasks.len();
                self.proj = p;
                self.apply_column_prefs();
                self.path = None;
                self.mpp_base = None;
                self.dirty = false;
                self.undo.clear();
                self.redo.clear();
                self.sel = if n > 0 { vec![0] } else { vec![] };
                self.welcome_hidden = true;
                if !matches!(self.view, View::Grid | View::Board | View::Gantt | View::Tracking | View::TaskSheet) {
                    self.view = View::Grid;
                }
                self.grid_scroll_x = 0.0;
                self.board_scroll = 0.0;
                self.reset_view_for_project();
                self.status = format!("Opened “{}” from a shared link. Save it to keep your own copy.", self.proj.name);
            }
            Err(e) => self.dialog = Some(Dialog::Message { title: "Couldn't open the link".into(), text: e }),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn pick_open(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Open Project")
            .add_filter("All project files", &["mpp", "mpt", "mpx", "xml", "csv", "tsv", crate::files::NATIVE_EXT])
            .add_filter("Microsoft Project (.mpp)", &["mpp"])
            .add_filter("Microsoft Project template (.mpt)", &["mpt"])
            .add_filter("MPX (.mpx)", &["mpx"])
            .add_filter("Project XML (.xml)", &["xml"])
            .add_filter("Task list (.csv, .tsv)", &["csv", "tsv"])
            .add_filter("PlanDeck (.plandeck)", &[crate::files::NATIVE_EXT])
            .pick_file()
        {
            self.open_path(p);
        }
    }

    /// The browser's file chooser; the chosen file opens on a later frame (see `open_picked`).
    #[cfg(target_arch = "wasm32")]
    fn pick_open(&mut self) {
        crate::storage::pick_file(PLAN_FILES, "open");
    }

    /// Run `a` now, or ask to save first if there are unsaved changes.
    fn guarded(&mut self, a: Action) {
        if self.dirty {
            self.dialog = Some(Dialog::ConfirmDiscard { then: a, why: None });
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
                self.welcome_hidden = false;
                self.status = "New project – type a task name in the first row to start".into();
            }
            Action::LoadTemplate(id) => {
                if let Some(p) = crate::templates::build(id, self.today) {
                    self.proj = p;
                    self.apply_column_prefs();
                    self.path = None;
                    self.mpp_base = None;
                    self.dirty = false;
                    self.undo.clear();
                    self.redo.clear();
                    self.sel = vec![];
                    self.reset_view_for_project();
                    self.status = format!("Here's a plan for \"{}\". Change anything you like – click a name to rename it.", self.proj.name);
                }
            }
            Action::RestoreRecovery => self.restore_recovery(),
            Action::OpenSharedLink(s) => self.open_shared(&s),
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
        // a row picked before the task list changed (a drag, a menu) may be gone
        self.sel.retain(|&i| i < n);
        match a {
            Action::New | Action::Open | Action::OpenPath(_) | Action::LoadSample | Action::LoadTemplate(_) | Action::RestoreRecovery | Action::OpenSharedLink(_) => self.guarded(a),
            Action::DiscardRecovery => {
                self.discard_recovery();
                self.status = "Thrown away".into();
            }
            Action::StartBlank => {
                self.welcome_hidden = true;
                if self.proj.tasks.is_empty() {
                    if !matches!(self.view, View::Grid | View::Gantt) {
                        self.view = View::Grid;
                    }
                    self.start_edit(0, Col::Name);
                }
            }
            Action::ToggleSimple => {
                self.prefs.simple = !self.prefs.simple;
                self.save_prefs();
                if self.prefs.simple && !crate::modern::view_in_simple(self.view) {
                    self.view = View::Grid;
                }
                if self.prefs.simple {
                    self.show_critical = false;
                    self.show_baseline = false;
                    self.show_wbs = false;
                }
                self.status = if self.prefs.simple { "Simple mode: just the basics, in everyday words" } else { "All tools are showing, with Microsoft Project's names" }.into();
            }
            Action::SetScale(z) => {
                self.prefs.ui_scale = z;
                self.save_prefs();
            }
            Action::SetZoom(z) => {
                let dir = z as i32 - self.zoom as i32;
                self.zoom_keep_center(dir);
            }
            Action::LinkPair(pu, su) => self.do_after(pu, su),
            Action::MarkDone(i) => {
                if i < self.proj.tasks.len() {
                    self.sel = vec![i];
                    self.apply(Action::Percent(100), ctx);
                }
            }
            Action::RevealTaskInfo(i) => {
                self.apply(Action::RevealTask(i), ctx);
                self.apply(Action::TaskInfo, ctx);
            }
            Action::ShowAttention => {
                let r = ctx.content_rect();
                self.palette = None;
                self.menu = Some((Menu::Attention, pos2(r.center().x - 170.0, r.top() + 120.0)));
            }
            Action::ShowTips => {
                self.prefs.tips_done = false;
                self.tip_step = 0;
                self.dialog = None;
                self.save_prefs();
            }
            Action::Quit => {
                if !self.dirty || self.quit_or_ask() {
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
            Action::ExportXml => self.export(Export::Xml),
            Action::ExportCsv => self.export(Export::Csv),
            Action::ExportIcs => self.export(Export::Ics),
            Action::ShareLink => self.share_link(),
            Action::Undo => {
                if let Some(p) = self.undo.pop() {
                    let layout = (self.proj.grid_order.clone(), self.proj.grid_hidden.clone());
                    self.redo.push(std::mem::replace(&mut self.proj, p));
                    (self.proj.grid_order, self.proj.grid_hidden) = layout;
                    self.proj.schedule();
                    self.dirty = true;
                    self.sel.retain(|&i| i < self.proj.tasks.len());
                    self.task_list_replaced();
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
                    self.task_list_replaced();
                    self.status = "Redo".into();
                }
            }
            Action::Copy => {
                self.copy_selection();
            }
            Action::Cut => {
                if self.copy_selection() > 0 {
                    let copied = self.task_clip.as_ref().map(|c| c.tasks.len()).unwrap_or(0);
                    self.apply(Action::Delete, ctx);
                    if copied > 0 {
                        self.notify_undoable(format!("Cut {}", task_count(copied)));
                    }
                }
            }
            Action::Paste => self.paste_selection(),
            Action::Duplicate => self.duplicate_selection(),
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
                let mut t = Task::new(uid, if ms { "<New Milestone>" } else { "<New Task>" }, if ms { 0 } else { self.proj.minutes_per_day });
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
                let mut t = Task::new(uid, "<New Summary Task>", self.proj.minutes_per_day);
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
                let before = self.proj.clone();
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
                if made == 0 {
                    self.status = "Those tasks are already linked.".into();
                    return;
                }
                // the undo step is the plan as it was before the links
                let now = std::mem::replace(&mut self.proj, before);
                self.checkpoint();
                self.proj = now;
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
                let was_done: Vec<bool> = self.proj.tasks.iter().map(|t| t.percent >= 100).collect();
                for &i in &self.sel.clone() {
                    let end = self.proj.subtree_end(i);
                    for j in i..end {
                        self.proj.set_percent(j, p);
                    }
                }
                self.changed();
                let newly = self.proj.tasks.iter().enumerate().any(|(i, t)| !t.summary && t.percent >= 100 && !was_done.get(i).copied().unwrap_or(true));
                if newly {
                    let all = self.proj.tasks.iter().filter(|t| !t.summary).all(|t| t.percent >= 100);
                    self.celebrate(ctx, all);
                    if all {
                        self.status = "Everything is done – well done!".into();
                    } else if self.sel.len() == 1 {
                        let name = self.proj.tasks[self.sel[0]].name.clone();
                        self.notify_undoable(format!("\"{name}\" is done!"));
                    }
                }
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
                if ON_WEB && v == View::Assistant {
                    return;
                }
                if self.simple() && !crate::modern::view_in_simple(v) {
                    self.status = format!("{} is one of the extra views – turn off Simple mode in the sidebar to see it.", crate::modern::view_title(v).0);
                    return;
                }
                self.view = v;
                self.edit = None;
                if v == View::Assistant {
                    self.assistant.focus_input = true;
                }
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
                self.proj.ensure_resource_calendar(uid);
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
                        self.proj.delete_resource(r);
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
                if self.view == View::Grid && self.prefs.grid_group != GridGroup::None {
                    // grouped Grid: the Expand/Collapse buttons fold the group headings
                    if c {
                        let open = std::collections::HashSet::new();
                        let rows = crate::grid::build_grid_rows(
                            &self.proj,
                            &self.filter,
                            &self.grid_filter,
                            self.prefs.hide_done,
                            self.today,
                            self.prefs.grid_group,
                            &self.prefs.grid_sort,
                            &open,
                        );
                        self.grid_groups_closed = rows
                            .iter()
                            .filter_map(|r| match r {
                                crate::grid::GridRow::Group { key, .. } => Some(key.clone()),
                                _ => None,
                            })
                            .collect();
                    } else {
                        self.grid_groups_closed.clear();
                    }
                    if c {
                        self.sel.clear();
                    }
                    return;
                }
                for t in self.proj.tasks.iter_mut() {
                    t.collapsed = c && t.summary;
                }
                if c {
                    self.sel.clear();
                }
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
            Action::AutoFitColumn(c) => self.auto_fit_grid_column(c, ctx),
            Action::AutoFitColumns => self.auto_fit_grid_columns(ctx),
            Action::SortGrid(c, desc, add) => self.sort_grid_column(c, desc, add),
            Action::RemoveGridSort(c) => self.remove_grid_sort(c),
            Action::ReverseGridSort(c) => self.reverse_grid_sort(c),
            Action::ClearGridSort => self.clear_grid_sort(),
            Action::ClearGridFilters => self.clear_grid_filters(),
            Action::ResetGridView => self.reset_grid_view(),
            Action::SaveGridView => {
                let mut n = self.prefs.saved_views.len() + 1;
                while self.prefs.saved_views.iter().any(|v| v.name.eq_ignore_ascii_case(&format!("View {n}"))) {
                    n += 1;
                }
                self.dialog = Some(Dialog::SaveView { name: format!("View {n}"), error: String::new() });
            }
            Action::ApplyGridView(k) => self.apply_saved_view(k),
            Action::DeleteGridView(k) => self.delete_saved_view(k),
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
            Action::ToggleDoneTasks => {
                self.prefs.hide_done = !self.prefs.hide_done;
                self.save_prefs();
                self.grid_scroll_y = 0.0;
                self.scroll_y = 0.0;
                if self.prefs.hide_done {
                    let vis = self.visible_rows();
                    self.sel.retain(|i| vis.binary_search(i).is_ok());
                    let n = self.hidden_done_count();
                    self.status = match n {
                        0 => "Completed tasks will be hidden – none are complete yet.".into(),
                        1 => "1 completed task hidden".into(),
                        _ => format!("{n} completed tasks hidden"),
                    };
                } else {
                    self.status = "Showing completed tasks".into();
                }
            }
            Action::ToggleTimelineStrip => self.show_timeline = !self.show_timeline,
            Action::ToggleSidebar if self.compact => self.drawer_open = !self.drawer_open,
            Action::ToggleSidebar => {
                self.prefs.sidebar_collapsed = !self.prefs.sidebar_collapsed;
                self.save_prefs();
            }
            Action::SetTheme(m) => {
                self.prefs.theme = m;
                self.save_prefs();
                self.status = format!("Theme: {}", m.label());
            }
            Action::SetAutoSave(m) => {
                self.prefs.autosave_seconds = m;
                self.set_autosave(true);
            }
            Action::ToggleAutoSave => {
                let on = self.prefs.autosave && self.path.is_some();
                self.set_autosave(!on);
            }
            Action::CommandPalette => {
                self.menu = None;
                self.palette = if self.palette.is_some() { None } else { Some(crate::modern::Palette::default()) };
            }
            Action::OpenMenu(m) => {
                let filter_view = matches!(self.view, View::Grid | View::Gantt | View::Tracking | View::TaskSheet);
                if matches!(m, Menu::Sort | Menu::Group | Menu::Views) || !filter_view {
                    self.view = View::Grid;
                }
                let r = ctx.content_rect();
                self.palette = None;
                self.menu = Some((m, pos2((r.right() - 300.0).max(r.left() + 12.0), r.top() + 120.0)));
            }
            Action::FocusSearch => self.focus_search = true,
            Action::GoToToday => match self.view {
                View::Calendar => self.cal_month = self.today,
                View::Workload => self.work_scroll_x = self.work_today_scroll,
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
                    if !crate::grid::filter_matches(&self.proj, &self.grid_filter, i, self.today) {
                        self.grid_filter = GridFilter::default();
                    }
                    if self.done_hidden(i) {
                        self.prefs.hide_done = false;
                        self.save_prefs();
                    }
                    // make sure the group (or a summary task's outline) isn't folded shut
                    if self.prefs.grid_group != GridGroup::None {
                        if self.proj.tasks[i].summary {
                            // grouped views show the work, not summary rows
                            self.prefs.grid_group = GridGroup::None;
                            self.save_prefs();
                        } else if let Some(key) = self.grid_group_key(i) {
                            self.grid_groups_closed.remove(&key);
                        }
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
                    self.sel = if self.view == View::Grid { self.grid_task_rows() } else { self.visible_rows() };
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

    /// Views where the task selection is visible and copying, pasting and duplicating apply.
    fn in_task_view(&self) -> bool {
        matches!(self.view, View::Grid | View::Board | View::Gantt | View::Tracking | View::TaskSheet)
    }

    /// Rows that start a copy of the selection: selected rows that aren't inside another
    /// selected row, in document order.
    fn selection_roots(&self) -> Vec<usize> {
        let mut roots: Vec<usize> = self.sel.iter().copied().filter(|&r| r < self.proj.tasks.len()).collect();
        roots.sort_unstable();
        roots.dedup();
        let mut out = vec![];
        let mut covered = 0;
        for r in roots {
            if r < covered {
                continue;
            }
            covered = self.proj.subtree_end(r);
            out.push(r);
        }
        out
    }

    /// Remember the selected tasks for pasting. Returns how many tasks were copied.
    fn copy_selection(&mut self) -> usize {
        if !self.in_task_view() {
            self.status = "Open the Grid, Gantt or Board to copy tasks.".into();
            return 0;
        }
        if self.sel.is_empty() {
            self.status = "Select the tasks to copy first.".into();
            return 0;
        }
        let clip = self.proj.copy_rows(&self.sel);
        if clip.is_empty() {
            self.status = "Select the tasks to copy first.".into();
            return 0;
        }
        let n = clip.tasks.len();
        self.task_clip = Some(clip);
        self.status = format!("Copied {}", task_count(n));
        n
    }

    /// Where a paste or duplicate goes and at which outline level: after the last selected
    /// task's subtree, as its sibling.
    fn paste_spot(&self) -> (usize, u32) {
        match self.selection_roots().last() {
            Some(&last) => (self.proj.subtree_end(last), self.proj.tasks[last].level),
            None => (self.proj.tasks.len(), 1),
        }
    }

    fn paste_selection(&mut self) {
        if !self.in_task_view() {
            self.status = "Open the Grid, Gantt or Board to paste tasks.".into();
            return;
        }
        let Some(clip) = self.task_clip.clone() else {
            self.status = "Nothing to paste – copy or cut tasks first.".into();
            return;
        };
        let (at, level) = self.paste_spot();
        let new_people = clip
            .resources
            .iter()
            .filter(|r| !self.proj.resources.iter().any(|x| x.name.eq_ignore_ascii_case(&r.name)))
            .count();
        self.checkpoint();
        let roots = self.proj.paste_rows(&clip, at, level);
        self.changed();
        self.select_pasted(roots);
        let mut message = format!("Pasted {}", task_count(clip.tasks.len()));
        if new_people > 0 {
            message.push_str(&format!(" and added {}", people_count(new_people)));
        }
        self.notify_undoable(message);
    }

    fn duplicate_selection(&mut self) {
        if !self.in_task_view() {
            self.status = "Open the Grid, Gantt or Board to duplicate tasks.".into();
            return;
        }
        let roots = self.selection_roots();
        if roots.is_empty() {
            self.status = "Select the tasks to duplicate first.".into();
            return;
        }
        let last = *roots.last().unwrap();
        let clip = self.proj.copy_rows(&roots);
        let (at, level) = (self.proj.subtree_end(last), self.proj.tasks[last].level);
        self.checkpoint();
        let rows = self.proj.paste_rows(&clip, at, level);
        self.changed();
        self.select_pasted(rows);
        self.notify_undoable(format!("Duplicated {}", task_count(clip.tasks.len())));
    }

    fn select_pasted(&mut self, roots: Vec<usize>) {
        self.anchor = roots.first().copied();
        self.pending_scroll_to = self.anchor;
        self.sel = roots;
        self.view_tasks();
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
            Col::Duration => self.proj.fmt_dur(t.duration),
            Col::Start => fmt_date(t.start),
            Col::Finish => fmt_date(t.finish),
            Col::Pred => p.pred_text(t),
            Col::Res => p.resource_names(t),
            Col::Pct => format!("{}%", t.percent),
            Col::Work => format!("{} hrs", fmt_num(p.rollup_cost_work()[row].1)),
            Col::Cost => money(p.rollup_cost_work()[row].0, &p.currency),
            Col::Slack => self.proj.fmt_dur(t.slack.max(0)),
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
            let q = crate::easy::parse_quick_add(&self.proj, &text, self.today, None);
            let uid = self.proj.alloc_uid();
            let mut t = Task::new(uid, &q.name, self.proj.minutes_per_day);
            t.level = self.proj.tasks.last().map(|l| if l.summary { l.level + 1 } else { l.level }).unwrap_or(1);
            self.proj.tasks.push(t);
            self.welcome_hidden = true;
            if let Some(said) = self.apply_quick_add(n, &q) {
                self.notify_undoable(format!("Added \"{}\": {said}", q.name));
            }
            self.changed();
            self.sel = vec![n];
            return true;
        }
        let current = if e.col == Col::Pct { self.cell_text(e.row, e.col).trim_end_matches('%').to_string() } else { self.cell_text(e.row, e.col) };
        if text == current.trim() {
            return true;
        }
        match e.col {
            Col::Name => {
                self.checkpoint();
                // a task just inserted can be typed as a sentence too ("Bake cake 2 days @Sam")
                let fresh = matches!(self.proj.tasks[e.row].name.as_str(), "<New Task>" | "<New Milestone>");
                if fresh && !self.proj.tasks[e.row].summary {
                    let q = crate::easy::parse_quick_add(&self.proj, &text, self.today, Some(e.row));
                    self.proj.tasks[e.row].name = q.name.clone();
                    if let Some(said) = self.apply_quick_add(e.row, &q) {
                        self.notify_undoable(format!("Added \"{}\": {said}", q.name));
                    }
                } else {
                    self.proj.tasks[e.row].name = text;
                }
            }
            Col::Duration => match self.proj.parse_dur(&text) {
                Some(d) if d >= 0 => {
                    self.checkpoint();
                    self.proj.set_duration(e.row, d);
                }
                _ => {
                    self.status = format!("'{text}' isn't a valid duration. Try 3d, 2w, 4h or 1.5 days.");
                    return false;
                }
            },
            Col::Start => match parse_date(&text) {
                Some(d) => {
                    self.checkpoint();
                    let dt = self.proj.task_calendar(&self.proj.tasks[e.row]).day_start(d);
                    self.proj.set_start(e.row, dt);
                }
                None => {
                    self.status = format!("'{text}' isn't a date I can read. Try 2026-12-07 or 7 Dec 2026.");
                    return false;
                }
            },
            Col::Finish => match parse_date(&text) {
                Some(d) => {
                    let t = &self.proj.tasks[e.row];
                    let cal = self.proj.task_calendar(t);
                    let dur = cal.work_between(t.start, cal.day_end(d));
                    if dur < 0 {
                        self.status = "The finish can't be before the start.".into();
                        return false;
                    }
                    self.checkpoint();
                    self.proj.set_duration(e.row, dur);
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
                    self.proj.set_percent(e.row, v.round() as u8);
                }
                _ => {
                    self.status = "Enter a percentage between 0 and 100.".into();
                    return false;
                }
            },
            Col::Custom(k) => {
                let k = k as usize;
                let value = match self.proj.custom_input(k, &text) {
                    Ok(v) => v,
                    Err(why) => {
                        self.status = why.into();
                        return false;
                    }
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

/// "1 task" or "3 tasks".
fn task_count(n: usize) -> String {
    format!("{n} task{}", if n == 1 { "" } else { "s" })
}

/// "1 person" or "3 people".
fn people_count(n: usize) -> String {
    format!("{n} {}", if n == 1 { "person" } else { "people" })
}
