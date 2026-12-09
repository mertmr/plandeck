//! The windows for the plan-wide tools: odds of finishing on time, the time machine,
//! comparing with another file, merging another copy, and the status report.

use crate::app::*;
use crate::dialogs::{
    body, btn, check, dialog, footer, hint, para, section, segmented, Btn, Dialog,
};
use crate::diff::{self, Comparison, ItemKind, MergePlan, TaskChangeKind};
use crate::forecast::{self, Forecast, Spread};
use crate::recovery::{self, Goal, Rescue};
use crate::history::Version;
use crate::icons::{draw as icon, Icon};
use crate::model::*;
use crate::modern::{md, rg, sb};
use crate::report::Report;
use chrono::{NaiveDate, NaiveDateTime};
use egui::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------------------
// State of each window
// ---------------------------------------------------------------------------------------

/// A forecast running in the background.
pub struct Job {
    pub done: Arc<AtomicUsize>,
    pub runs: usize,
    pub result: Arc<Mutex<Option<Forecast>>>,
    /// Set when the run stopped because of a bug, so the window doesn't wait for ever.
    pub failed: Arc<AtomicBool>,
}

pub struct ForecastState {
    pub spread: Spread,
    pub job: Option<Job>,
    pub result: Option<Forecast>,
    /// "Chance to be done by" date, as typed.
    pub target: String,
}

/// Ways to get back on track, being worked out in the background.
pub struct RescueJob {
    /// Share done, in thousandths.
    pub done: Arc<AtomicUsize>,
    pub result: Arc<Mutex<Option<Rescue>>>,
    pub failed: Arc<AtomicBool>,
}

pub struct RescueState {
    /// The task to get done (None = the whole project).
    pub task: Option<u32>,
    /// The date it's needed by, as typed.
    pub by: String,
    pub job: Option<RescueJob>,
    pub result: Option<Rescue>,
    /// The option picked (index into the result's fixes).
    pub sel: usize,
    pub error: String,
}

pub struct HistoryState {
    pub file: PathBuf,
    pub versions: Vec<Version>,
    /// Selected version (index into `versions`).
    pub sel: Option<usize>,
    /// The selected version and what changed from it to now.
    pub loaded: Option<(String, Project, Comparison)>,
    pub name: String,
    pub error: String,
}

pub struct CompareState {
    pub other: String,
    pub path: PathBuf,
    pub cmp: Comparison,
}

pub struct MergeState {
    pub other: String,
    pub plan: MergePlan,
    /// Where the merge started from, in words.
    pub base_note: String,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Since {
    Week,
    Baseline,
    Nothing,
}

pub struct ReportState {
    pub since: Since,
    pub with_forecast: bool,
    pub report: Report,
    /// The version a week ago (when there is one) and how to call it.
    pub week: Option<(Project, String)>,
    pub forecast: Option<Forecast>,
    /// The forecast being worked out; the report is shown without it meanwhile.
    pub pending: Option<Job>,
}

// ---------------------------------------------------------------------------------------
// Opening the windows
// ---------------------------------------------------------------------------------------

fn start_forecast(p: &Project, spread: Spread, ctx: &Context) -> Job {
    let runs = forecast::RUNS;
    let done = Arc::new(AtomicUsize::new(0));
    let result = Arc::new(Mutex::new(None));
    let (d2, r2, ctx2) = (done.clone(), result.clone(), ctx.clone());
    let plan = p.clone();
    let work = move || {
        let f = forecast::run(&plan, runs, spread, |share| {
            d2.store((share * runs as f64) as usize, Ordering::Relaxed);
            ctx2.request_repaint();
            // stop once no window waits for it (closed, or started again): on a large plan
            // it would go on for minutes
            Arc::strong_count(&r2) > 1
        });
        if let Ok(mut slot) = r2.lock() {
            *slot = Some(f);
        }
        ctx2.request_repaint();
    };
    let failed = Arc::new(AtomicBool::new(false));
    run_job(failed.clone(), ctx.clone(), work);
    Job { done, runs, result, failed }
}

/// What a window says when the work behind it stopped because of a bug.
const JOB_BUG: &str = "This stopped because of a bug in PlanDeck. Your plan wasn't changed. Try again, or close this window.";

/// Runs `work` in the background. A bug in it sets `failed` rather than leaving the
/// window waiting for ever. The browser build has no threads; there it runs before the
/// window opens.
fn run_job(failed: Arc<AtomicBool>, ctx: Context, work: impl FnOnce() + Send + 'static) {
    let go = move || {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() {
            failed.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(go);
    #[cfg(target_arch = "wasm32")]
    go();
}

fn start_rescue(p: &Project, goal: Goal, today: NaiveDate, ctx: &Context) -> RescueJob {
    let done = Arc::new(AtomicUsize::new(0));
    let result = Arc::new(Mutex::new(None));
    let (d2, r2, ctx2) = (done.clone(), result.clone(), ctx.clone());
    let plan = p.clone();
    let goal = goal.as_of(today);
    let work = move || {
        let mut r = recovery::find(&plan, &goal);
        d2.store(150, Ordering::Relaxed);
        ctx2.request_repaint();
        recovery::add_odds(&plan, &mut r, recovery::ODDS_RUNS, |share| {
            d2.store(150 + (share * 850.0) as usize, Ordering::Relaxed);
            ctx2.request_repaint();
        });
        if let Ok(mut slot) = r2.lock() {
            *slot = Some(r);
        }
        ctx2.request_repaint();
    };
    let failed = Arc::new(AtomicBool::new(false));
    run_job(failed.clone(), ctx.clone(), work);
    RescueJob { done, result, failed }
}

impl PlanApp {
    /// "Get back on track": ways to meet the first missed deadline (or the baseline finish).
    pub fn open_rescue(&mut self, ctx: &Context) {
        let goal = recovery::default_goal(&self.proj);
        let st = RescueState {
            task: goal.task,
            by: fmt_date_short(goal.by.date()),
            job: Some(start_rescue(&self.proj, goal, self.today, ctx)),
            result: None,
            sel: 0,
            error: String::new(),
        };
        self.dialog = Some(Dialog::Rescue(st));
    }

    pub fn open_forecast(&mut self, ctx: &Context) {
        let spread = Spread::default();
        let job = start_forecast(&self.proj, spread, ctx);
        self.dialog = Some(Dialog::Forecast(ForecastState {
            spread,
            job: Some(job),
            result: None,
            target: String::new(),
        }));
    }

    pub fn open_history(&mut self) {
        let Some(file) = self.path.clone() else {
            self.dialog = Some(Dialog::Message { title: "Time machine".into(), text: "Save the plan first. From then on PlanDeck keeps a copy each time it's saved, so you can go back to any earlier version.".into() });
            return;
        };
        // what's on screen now is the newest version
        if self.dirty && !self.save() {
            return;
        }
        // the copy of this save is kept in the background; make sure it's there
        let _ = crate::history::record(&file, &self.proj);
        let versions = crate::history::list(&file);
        let mut st = HistoryState {
            file,
            sel: None,
            loaded: None,
            name: String::new(),
            error: String::new(),
            versions,
        };
        // start on the version before the newest (the newest is usually the plan as it is now)
        let n = st.versions.len();
        if n > 0 {
            self.history_select(&mut st, n.saturating_sub(2));
        }
        self.dialog = Some(Dialog::History(st));
    }

    fn history_select(&self, st: &mut HistoryState, k: usize) {
        st.sel = Some(k);
        st.error.clear();
        let v = &st.versions[k];
        st.name = v.label.clone();
        match crate::history::load(&st.file, &v.id) {
            Ok(old) => {
                let cmp = diff::compare(&old, &self.proj);
                st.loaded = Some((v.id.clone(), old, cmp));
            }
            Err(e) => {
                st.loaded = None;
                st.error = e;
            }
        }
    }

    pub fn open_compare(&mut self) {
        // in the browser the file arrives on a later frame and goes to `compare_with`
        #[cfg(target_arch = "wasm32")]
        crate::storage::pick_file(crate::app::PLAN_FILES, "compare");
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = pick_plan("Compare with another file") {
            self.compare_with(path);
        }
    }

    pub fn compare_with(&mut self, path: PathBuf) {
        match crate::cli::open(&path) {
            Ok(other) => {
                let cmp = diff::compare(&other, &self.proj);
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::Compare(CompareState {
                    other: name,
                    path,
                    cmp,
                }));
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message {
                    title: "Couldn't open the file".into(),
                    text: e,
                })
            }
        }
    }

    pub fn open_merge(&mut self, path: Option<PathBuf>) {
        #[cfg(target_arch = "wasm32")]
        let Some(path) = path else {
            crate::storage::pick_file(crate::app::PLAN_FILES, "merge");
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let Some(path) = path.or_else(|| pick_plan("Merge changes from another copy")) else {
            return;
        };
        let theirs = match crate::cli::open(&path) {
            Ok(p) => p,
            Err(e) => {
                self.dialog = Some(Dialog::Message {
                    title: "Couldn't open the file".into(),
                    text: e,
                });
                return;
            }
        };
        // the version both copies started from: one of the versions kept of this plan, or the
        // file as it was opened
        let mut cands: Vec<Project> = self
            .path
            .as_ref()
            .map(|f| crate::history::recent(f, 60))
            .unwrap_or_default();
        if let Some((_, b)) = &self.mpp_base {
            let mut b = b.clone();
            b.schedule();
            cands.push(b);
        }
        let base = diff::guess_base(&cands, &self.proj, &theirs).cloned();
        let plan = diff::plan_merge(base.as_ref(), &self.proj, &theirs);
        let base_note = if plan.has_base {
            "Changes are found by comparing both copies with the version they started from, which PlanDeck kept."
        } else {
            "PlanDeck doesn't have the version both copies started from, so every difference is listed. Tick the ones to take from their copy."
        }
        .to_string();
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if plan.items.is_empty() {
            self.dialog = Some(Dialog::Message {
                title: "Nothing to merge".into(),
                text: format!("\"{name}\" has no changes your plan doesn't already have."),
            });
            return;
        }
        self.dialog = Some(Dialog::Merge(MergeState {
            other: name,
            plan,
            base_note,
        }));
    }

    pub fn open_report(&mut self) {
        let week = self.path.as_ref().and_then(|f| crate::cli::week_ago(f));
        let has_baseline = self.proj.tasks.iter().any(|t| t.baseline.is_some());
        let since = if week.is_some() {
            Since::Week
        } else if has_baseline {
            Since::Baseline
        } else {
            Since::Nothing
        };
        // the forecast is started by the window, in the background: on a large plan it takes seconds
        let mut st = ReportState {
            since,
            with_forecast: true,
            report: Report::build(&self.proj, None, self.today, None),
            week,
            forecast: None,
            pending: None,
        };
        self.rebuild_report(&mut st);
        self.dialog = Some(Dialog::Report(st));
    }

    fn rebuild_report(&self, st: &mut ReportState) {
        let fc = if st.with_forecast {
            st.forecast.as_ref()
        } else {
            None
        };
        let mut p = self.proj.clone();
        let since = match st.since {
            Since::Week => st.week.as_ref().map(|(o, l)| (o, l.clone())),
            _ => None,
        };
        if st.since != Since::Baseline {
            for t in p.tasks.iter_mut() {
                t.baseline = None;
            }
        }
        st.report = Report::build(&p, since, self.today, fc);
    }

    /// Restore an earlier version (undoable).
    fn restore_version(&mut self, old: &Project, when: &str) {
        self.checkpoint();
        let keep_cols = (self.proj.grid_order.clone(), self.proj.grid_hidden.clone());
        self.proj = old.clone();
        (self.proj.grid_order, self.proj.grid_hidden) = keep_cols;
        self.changed();
        self.notify_undoable(format!("Went back to the version from {when}"));
    }

    /// Use an earlier version's dates as the baseline (undoable).
    fn baseline_from(&mut self, old: &Project, when: &str) {
        self.checkpoint();
        let mut n = 0;
        for t in self.proj.tasks.iter_mut() {
            if let Some(o) = old.tasks.iter().find(|o| o.uid == t.uid) {
                t.baseline = Some((o.start, o.finish));
                n += 1;
            }
        }
        self.changed();
        self.show_baseline = true;
        self.notify_undoable(format!(
            "The baseline is now the plan as it was {when} ({n} tasks)"
        ));
    }

    // -----------------------------------------------------------------------------------
    // Drawing
    // -----------------------------------------------------------------------------------

    /// Show one of these windows; returns false when it should close.
    pub fn show_power_dialog(&mut self, ctx: &Context, d: &mut Dialog) -> bool {
        match d {
            Dialog::Forecast(st) => self.forecast_dialog(ctx, st),
            Dialog::History(st) => self.history_dialog(ctx, st),
            Dialog::Compare(st) => self.compare_dialog(ctx, st),
            Dialog::Merge(st) => self.merge_dialog(ctx, st),
            Dialog::Report(st) => self.report_dialog(ctx, st),
            Dialog::Rescue(st) => self.rescue_dialog(ctx, st),
            _ => true,
        }
    }

    fn forecast_dialog(&mut self, ctx: &Context, st: &mut ForecastState) -> bool {
        // pick up a finished run
        if let Some(job) = &st.job {
            if let Some(f) = job.result.lock().ok().and_then(|mut s| s.take()) {
                if st.target.is_empty() {
                    st.target = fmt_date_short(f.percentile(80.0).date());
                }
                st.result = Some(f);
                st.job = None;
            } else if job.failed.load(Ordering::Relaxed) {
                st.job = None;
            }
        }
        let t = th();
        let today = self.today;
        let mut rerun = false;
        let mut add_cols = false;
        let mut reveal: Option<u32> = None;
        let r = dialog(ctx, "forecast", 680.0, "Odds of finishing on time", Some("PlanDeck runs the plan thousands of times with each unfinished task taking a little more or less time, and counts when it finishes."), |ui| {
            body(ui, |ui| {
                ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 300.0).clamp(240.0, 560.0)).auto_shrink([false, true]).show(ui, |ui| {
                    match (&st.result, &st.job) {
                        (_, Some(job)) => {
                            let share = job.done.load(Ordering::Relaxed) as f32 / job.runs.max(1) as f32;
                            ui.add_space(30.0);
                            ui.add(ProgressBar::new(share).desired_width(ui.available_width()).text(format!("Running the plan {} times…", job.runs)));
                            ui.add_space(30.0);
                        }
                        (Some(f), None) => {
                            let chance = f.chance_on_plan();
                            let (col, word) = if chance >= 0.7 { (t.success, "Likely") } else if chance >= 0.4 { (t.warn, "Uncertain") } else { (t.danger, "Unlikely") };
                            ui.horizontal(|ui| {
                                let pill = RichText::new(format!(" {word} ")).font(sb(13.0)).color(col).background_color(mix(col, t.raised, 0.85));
                                ui.label(pill);
                                ui.label(RichText::new(format!("{} to finish by the planned {}", forecast::odds_words(chance), fmt_day(f.planned))).font(sb(16.0)).color(t.ink));
                            });
                            ui.add_space(4.0);
                            let w = (ui.available_width() - 24.0) / 3.0;
                            ui.horizontal(|ui| {
                                for (cap, pct) in [("Even odds (50%)", 50.0), ("Fairly sure (80%)", 80.0), ("Almost sure (95%)", 95.0)] {
                                    crate::dialogs::stat(ui, w, cap, &fmt_day(f.percentile(pct)));
                                }
                            });
                            histogram(ui, f);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Chance to be done by").font(rg(14.0)).color(t.ink2));
                                crate::dialogs::date_field(ui, &mut st.target, "fc_target", today);
                                if let Some(d) = parse_date(&st.target) {
                                    let c = f.chance_by(d.and_hms_opt(23, 59, 0).unwrap_or_default());
                                    ui.label(RichText::new(forecast::odds_words(c)).font(sb(14.0)).color(t.ink));
                                }
                            });
                            if !f.drivers.is_empty() {
                                section(ui, "What drives the risk", Some("Tasks whose length moves the finish most. Narrow their range, start them sooner or give them more help."));
                                for d in &f.drivers {
                                    let resp = ui.horizontal(|ui| {
                                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
                                        ui.painter().circle_filled(r.center(), 3.5, mix(t.danger, t.warn, 1.0 - d.impact as f32));
                                        ui.add(Label::new(RichText::new(&d.name).font(md(14.0)).color(t.ink)).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand)
                                    });
                                    if resp.inner.clicked() {
                                        reveal = Some(d.uid);
                                    }
                                    ui.add_space(-6.0);
                                    hint(ui, &format!("      on the critical path in {:.0}% of runs · could take {:.1}–{:.1} days", d.critical * 100.0, d.best_days, d.worst_days));
                                }
                            }
                            if !f.deadlines.is_empty() {
                                section(ui, "Deadlines", None);
                                for d in &f.deadlines {
                                    ui.label(RichText::new(format!("{} by {}: {}", d.name, fmt_day(d.deadline), forecast::odds_words(d.chance))).font(rg(14.0)).color(t.ink2));
                                }
                            }
                            section(ui, "How sure are the task lengths?", None);
                            hint(ui, &format!("{} of {} unfinished tasks have their own best and worst case. The others are", f.with_range, f.open_tasks));
                            if segmented(ui, &mut st.spread, &[(Spread::Exact, Spread::Exact.label()), (Spread::Some, Spread::Some.label()), (Spread::Lots, Spread::Lots.label())]) {
                                rerun = true;
                            }
                            let has_cols = self.proj.custom_fields.iter().any(|c| c.name == forecast::BEST_NAME);
                            if !has_cols {
                                ui.horizontal(|ui| {
                                    hint(ui, "Give tasks their own range in two columns that Microsoft Project also shows:");
                                    if btn(ui, "Add Best case / Worst case columns", Btn::Ghost).clicked() {
                                        add_cols = true;
                                    }
                                });
                            } else {
                                hint(ui, &format!("Type the days into the \"{}\" and \"{}\" columns of the Grid.", forecast::BEST_NAME, forecast::WORST_NAME));
                            }
                        }
                        (None, None) => crate::dialogs::error_banner(ui, JOB_BUG),
                    }
                });
            });
            footer(ui, |ui| btn(ui, "Close", Btn::Primary).clicked())
        });
        if rerun {
            st.result = None;
            st.job = Some(start_forecast(&self.proj, st.spread, ctx));
        }
        if add_cols {
            self.checkpoint();
            match forecast::ensure_fields(&mut self.proj) {
                Ok(_) => {
                    self.changed();
                    self.view = View::Grid;
                    self.status = format!("Added the \"{}\" and \"{}\" columns. Type a task's best and worst case in days.", forecast::BEST_NAME, forecast::WORST_NAME);
                    return false;
                }
                Err(e) => self.status = e,
            }
        }
        if let Some(uid) = reveal {
            if let Some(i) = self.proj.index_of_uid(uid) {
                self.actions.push(Action::RevealTask(i));
                return false;
            }
        }
        !(r.inner || r.closed)
    }

    fn rescue_dialog(&mut self, ctx: &Context, st: &mut RescueState) -> bool {
        if let Some(job) = &st.job {
            if let Some(r) = job.result.lock().ok().and_then(|mut s| s.take()) {
                st.result = Some(r);
                st.job = None;
                st.sel = 0;
            } else if job.failed.load(Ordering::Relaxed) {
                st.job = None;
                st.error = JOB_BUG.into();
            }
        }
        let t = th();
        let today = self.today;
        let mut rerun = false;
        let mut apply = false;
        let mut forecast = false;
        let mut ask = false;
        let mut reveal: Option<u32> = None;
        // what can be picked: the project, or a task with a deadline (and the one picked)
        let mut goals: Vec<(Option<u32>, String)> = vec![(None, "The whole project".into())];
        for tk in self.proj.tasks.iter().filter(|x| x.deadline.is_some() || Some(x.uid) == st.task) {
            goals.push((Some(tk.uid), tk.name.clone()));
        }
        let r = dialog(ctx, "rescue", 720.0, "Get back on track", Some("PlanDeck follows the tasks that decide the date, tries the changes a project manager would try, and checks each one's odds."), |ui| {
            body(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Get").font(rg(14.0)).color(t.ink2));
                    let cur = goals.iter().find(|g| g.0 == st.task).map(|g| g.1.clone()).unwrap_or_default();
                    let before = st.task;
                    ComboBox::from_id_salt("rescue_goal").selected_text(cur).width(240.0).show_ui(ui, |ui| {
                        for (u, name) in &goals {
                            ui.selectable_value(&mut st.task, *u, name);
                        }
                    });
                    if st.task != before {
                        // a task's own deadline is the natural date
                        if let Some(dl) = st.task.and_then(|u| self.proj.index_of_uid(u)).and_then(|i| self.proj.tasks[i].deadline) {
                            st.by = fmt_date_short(dl.date());
                        }
                    }
                    ui.label(RichText::new("done by").font(rg(14.0)).color(t.ink2));
                    crate::dialogs::date_field(ui, &mut st.by, "rescue_by", today);
                    if btn(ui, "Find ways", Btn::Secondary).clicked() {
                        rerun = true;
                    }
                });
                if !st.error.is_empty() {
                    crate::dialogs::error_banner(ui, &st.error);
                }
                ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 320.0).clamp(240.0, 600.0)).auto_shrink([false, true]).show(ui, |ui| {
                    match (&st.result, &st.job) {
                        (_, Some(job)) => {
                            let share = job.done.load(Ordering::Relaxed) as f32 / 1000.0;
                            ui.add_space(30.0);
                            let what = if share < 0.15 { "Trying changes…" } else { "Working out the odds of each option…" };
                            ui.add(ProgressBar::new(share).desired_width(ui.available_width()).text(what));
                            ui.add_space(30.0);
                        }
                        (Some(r), None) => {
                            if let Some(n) = recovery::overdue_note(r.overdue) {
                                crate::dialogs::error_banner(ui, &n);
                                ui.add_space(4.0);
                            }
                            if let Some(n) = recovery::cut_short_note(r).filter(|_| !r.on_track()) {
                                hint(ui, &n);
                                ui.add_space(4.0);
                            }
                            let odds = r.odds.map(|c| format!(" · {}", forecast::odds_words(c))).unwrap_or_default();
                            if r.on_track() {
                                let spare = crate::diff::work_days(&self.proj, r.finish, r.goal.by);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(" On track ").font(sb(13.0)).color(t.success).background_color(t.success_soft));
                                    ui.label(RichText::new(format!("{} is done {}, with {} to spare{odds}", cap(&r.goal_name), fmt_day(r.finish), recovery::days_words(spare))).font(sb(15.0)).color(t.ink));
                                });
                                if r.odds.is_some_and(|c| c < 0.8) {
                                    hint(ui, "The date is in the plan, but the odds are low. Pick an earlier date to find ways to make more room.");
                                    if btn(ui, "See what drives the risk", Btn::Ghost).clicked() {
                                        forecast = true;
                                    }
                                }
                                return;
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(format!(" {} late ", recovery::days_words(r.late_days))).font(sb(13.0)).color(t.danger).background_color(t.danger_soft));
                                ui.label(RichText::new(format!("{} is done {}, needed by {}{odds}", cap(&r.goal_name), fmt_day(r.finish), fmt_day(r.goal.by))).font(sb(15.0)).color(t.ink));
                            });
                            if r.fixes.is_empty() {
                                ui.add_space(8.0);
                                para(ui, "None of the changes PlanDeck can try brings it in. Shorten or take out tasks on the critical path, or agree on a later date.");
                                if let Some(h) = recovery::held_back_note(r) {
                                    hint(ui, &h);
                                }
                                return;
                            }
                            if r.none_meets() {
                                ui.add_space(4.0);
                                para(ui, "None of the changes PlanDeck can try gets it done by then. These are the ones that come closest: agree on a later date, or shorten or take out work on the tasks that decide it.");
                            }
                            ui.add_space(4.0);
                            for (k, f) in r.fixes.iter().enumerate() {
                                if let Some(uid) = fix_card(ui, k, f, k == st.sel, &self.proj.currency) {
                                    if uid == u32::MAX {
                                        st.sel = k;
                                    } else {
                                        reveal = Some(uid);
                                    }
                                }
                                ui.add_space(2.0);
                            }
                            if let Some(f) = r.fixes.get(st.sel) {
                                section(ui, &format!("What moves with option {}", letter(st.sel)), Some("Grey is the plan now, colour is with the changes. The red line is the date."));
                                before_after(ui, &self.proj, &f.plan, r.goal.by);
                            }
                            if let Some(h) = recovery::held_back_note(r) {
                                hint(ui, &h);
                            }
                            hint(ui, &format!("Tried {} changes. Odds come from running each option {} times with tasks taking a little more or less time.", r.tried, recovery::ODDS_RUNS));
                        }
                        _ => {}
                    }
                });
            });
            footer(ui, |ui| {
                let can = st.result.as_ref().is_some_and(|r| r.fixes.get(st.sel).is_some());
                if can && btn(ui, &format!("Make option {}'s changes", letter(st.sel)), Btn::Primary).clicked() {
                    apply = true;
                }
                // Claude can weigh what the planner can't: who can really do the work, and
                // whether a held-back clash is easy to sort out (not in the browser: no Claude Code)
                let late = st.result.as_ref().is_some_and(|r| !r.on_track());
                if !ON_WEB && late && btn(ui, "Ask Claude", Btn::Secondary).on_hover_text("Ask the Assistant to weigh these options and the changes PlanDeck held back").clicked() {
                    ask = true;
                }
                btn(ui, "Close", if can { Btn::Secondary } else { Btn::Primary }).clicked()
            })
        });
        if rerun {
            match parse_date(&st.by) {
                Some(d) => {
                    st.error.clear();
                    let goal = match st.task.and_then(|u| self.proj.index_of_uid(u)) {
                        Some(i) => Goal::task_by(self.proj.tasks[i].uid, self.proj.task_calendar(&self.proj.tasks[i]).day_end(d)),
                        None => Goal::project_by(&self.proj, d),
                    };
                    st.result = None;
                    st.job = Some(start_rescue(&self.proj, goal, self.today, ctx));
                }
                None => st.error = format!("I can't read the date \"{}\".", st.by),
            }
        }
        if forecast {
            self.actions.push(Action::ShowForecast);
            return false;
        }
        if ask {
            if let Some(r) = &st.result {
                self.assistant_ask_rescue(r);
                return false;
            }
        }
        if let Some(uid) = reveal {
            if let Some(i) = self.proj.index_of_uid(uid) {
                self.actions.push(Action::RevealTask(i));
                return false;
            }
        }
        if apply {
            if let Some((r, f)) = st.result.as_ref().and_then(|r| r.fixes.get(st.sel).map(|f| (r, f))) {
                let was = r.finish;
                self.checkpoint();
                recovery::apply_all(&mut self.proj, &f.moves());
                self.changed();
                let now = r.goal.finish_in(&self.proj);
                self.notify_undoable(format!(
                    "Made option {}'s changes: {} is now done {} (was {})",
                    letter(st.sel),
                    r.goal_name,
                    fmt_day(now),
                    fmt_day(was)
                ));
                return false;
            }
        }
        !(r.inner || r.closed)
    }

    fn history_dialog(&mut self, ctx: &Context, st: &mut HistoryState) -> bool {
        let t = th();
        let mut pick: Option<usize> = None;
        let mut restore = false;
        let mut baseline = false;
        let mut save_name = false;
        let mut reveal: Option<u32> = None;
        let n = st.versions.len();
        let r = dialog(ctx, "history", 860.0, "Time machine", Some("A copy of the plan is kept each time it's saved. Pick one to see what has changed since, or go back to it."), |ui| {
            body(ui, |ui| {
                if n == 0 {
                    para(ui, "No versions kept yet. One is kept each time you save.");
                    return;
                }
                finish_chart(ui, &st.versions, st.sel, &mut pick);
                let h = (ui.ctx().content_rect().height() - 420.0).clamp(200.0, 460.0).min((n as f32 * 54.0).max(260.0));
                ui.horizontal_top(|ui| {
                    // the list of versions, newest first
                    ui.vertical(|ui| {
                        ui.set_width(280.0);
                        ScrollArea::vertical().id_salt("hist_list").max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for k in (0..n).rev() {
                                let v = &st.versions[k];
                                let sel = st.sel == Some(k);
                                let (rect, resp) = ui.allocate_exact_size(vec2(270.0, 52.0), Sense::click());
                                if sel || resp.hovered() {
                                    ui.painter().rect_filled(rect, 8.0, if sel { t.accent_soft } else { t.hover });
                                }
                                let title = if v.label.is_empty() { when(v.saved, self.today) } else { format!("{}  ·  {}", v.label, when(v.saved, self.today)) };
                                let p = ui.painter();
                                p.text(pos2(rect.left() + 10.0, rect.top() + 15.0), Align2::LEFT_CENTER, title, md(13.5), if sel { t.accent_ink } else { t.ink });
                                let g = crate::modern::trunc(p, &v.headline, rg(12.0), t.ink3, rect.width() - 20.0);
                                p.galley(pos2(rect.left() + 10.0, rect.top() + 26.0), g, t.ink3);
                                if !v.label.is_empty() {
                                    icon(p, Icon::Flag, pos2(rect.right() - 14.0, rect.top() + 15.0), 12.0, t.accent);
                                }
                                if resp.clicked() {
                                    pick = Some(k);
                                }
                                if k + 1 == n {
                                    let _ = resp.on_hover_text("The newest version: the plan as last saved");
                                }
                            }
                        });
                    });
                    // a divider as tall as the list (a separator here would stretch the window)
                    let (r, _) = ui.allocate_exact_size(vec2(17.0, h), Sense::hover());
                    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, t.line));
                    // the selected version
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        crate::dialogs::error_banner(ui, &st.error);
                        let Some((_, old, cmp)) = &st.loaded else { return };
                        let Some(k) = st.sel else { return };
                        let v = &st.versions[k];
                        ui.label(RichText::new(format!("Since {}", when(v.saved, self.today))).font(sb(15.0)).color(t.ink));
                        ui.label(RichText::new(format!("{} tasks, {} done, finishing {}", v.tasks, v.done, v.finish.map(fmt_day).unwrap_or_default())).font(rg(12.5)).color(t.ink3));
                        ui.add_space(6.0);
                        ScrollArea::vertical().id_salt("hist_changes").max_height(h - 150.0).auto_shrink([false, true]).show(ui, |ui| {
                            if cmp.is_empty() {
                                para(ui, "The plan is the same as this version.");
                            } else {
                                reveal = changes_list(ui, cmp, &self.proj).or(reveal);
                            }
                        });
                        let _ = old;
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.add(crate::dialogs::input(&mut st.name).desired_width(200.0).hint_text("Name this version"));
                            if btn(ui, "Save name", Btn::Secondary).clicked() {
                                save_name = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            if btn(ui, "Go back to this version", Btn::Secondary).on_hover_text("Replace the plan with this version (you can undo it)").clicked() {
                                restore = true;
                            }
                            if btn(ui, "Use its dates as the baseline", Btn::Ghost).on_hover_text("Compare the plan against this version in the Tracking Gantt").clicked() {
                                baseline = true;
                            }
                        });
                    });
                });
            });
            footer(ui, |ui| btn(ui, "Close", Btn::Primary).clicked())
        });
        if let Some(k) = pick {
            self.history_select(st, k);
        }
        if save_name {
            if let Some(k) = st.sel {
                match crate::history::set_label(&st.file, &st.versions[k].id, &st.name) {
                    Ok(()) => st.versions[k].label = st.name.trim().to_string(),
                    Err(e) => st.error = e,
                }
            }
        }
        let label = st
            .sel
            .map(|k| when(st.versions[k].saved, self.today).to_lowercase())
            .unwrap_or_default();
        if restore {
            if let Some((_, old, _)) = st.loaded.take() {
                self.restore_version(&old, &label);
                return false;
            }
        }
        if baseline {
            if let Some((_, old, _)) = &st.loaded {
                let old = old.clone();
                self.baseline_from(&old, &label);
                return false;
            }
        }
        if let Some(uid) = reveal {
            if let Some(i) = self.proj.index_of_uid(uid) {
                self.actions.push(Action::RevealTask(i));
                return false;
            }
        }
        !(r.inner || r.closed)
    }

    fn compare_dialog(&mut self, ctx: &Context, st: &mut CompareState) -> bool {
        let t = th();
        let mut reveal = None;
        let mut merge = false;
        let r = dialog(
            ctx,
            "compare",
            640.0,
            &format!("Compared with \"{}\"", st.other),
            Some(&format!(
                "What's different in your plan from \"{}\".",
                st.other
            )),
            |ui| {
                body(ui, |ui| {
                    ui.label(RichText::new(st.cmp.headline()).font(sb(15.0)).color(t.ink));
                    if let (Some(a), Some(b)) = (st.cmp.finish_before, st.cmp.finish_after) {
                        hint(
                            ui,
                            &format!(
                                "Finish: {} in \"{}\", {} in yours",
                                fmt_day(a),
                                st.other,
                                fmt_day(b)
                            ),
                        );
                    }
                    ScrollArea::vertical()
                        .max_height((ui.ctx().content_rect().height() - 320.0).clamp(200.0, 520.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if st.cmp.is_empty() {
                                para(ui, "The plans are the same.");
                            } else {
                                reveal = changes_list(ui, &st.cmp, &self.proj);
                            }
                        });
                });
                footer(ui, |ui| {
                    let close = btn(ui, "Close", Btn::Primary).clicked();
                    if !st.cmp.is_empty()
                        && btn(ui, "Take their changes…", Btn::Secondary)
                            .on_hover_text("Merge what they changed into your plan")
                            .clicked()
                    {
                        merge = true;
                    }
                    close
                })
            },
        );
        if merge {
            let p = st.path.clone();
            self.open_merge(Some(p));
            return self.dialog.is_none();
        }
        if let Some(uid) = reveal {
            if let Some(i) = self.proj.index_of_uid(uid) {
                self.actions.push(Action::RevealTask(i));
                return false;
            }
        }
        !(r.inner || r.closed)
    }

    fn merge_dialog(&mut self, ctx: &Context, st: &mut MergeState) -> bool {
        let t = th();
        let mut apply = false;
        let mut all: Option<bool> = None;
        let conflicts = st.plan.conflicts();
        let sub = format!(
            "{} change{} in \"{}\"{}.",
            st.plan.items.len(),
            if st.plan.items.len() == 1 { "" } else { "s" },
            st.other,
            if conflicts > 0 {
                format!(", {conflicts} where you both changed the same thing")
            } else {
                String::new()
            }
        );
        let r = dialog(
            ctx,
            "merge",
            700.0,
            "Merge changes from another copy",
            Some(&sub),
            |ui| {
                body(ui, |ui| {
                    hint(ui, &st.base_note);
                    ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 340.0).clamp(200.0, 520.0)).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let mut last = u32::MAX;
                    for it in st.plan.items.iter_mut() {
                        if it.uid != last {
                            ui.add_space(6.0);
                            ui.label(RichText::new(&it.task).font(sb(14.0)).color(t.ink));
                            last = it.uid;
                        }
                        let conflict = matches!(it.kind, ItemKind::Conflict | ItemKind::RemoveConflict);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            let label = match it.kind {
                                ItemKind::Conflict => format!("{}  (you: {})", it.describe(), it.mine),
                                _ => it.describe(),
                            };
                            let resp = check(ui, &mut it.take, &label);
                            if conflict {
                                let _ = resp.on_hover_text("You both changed this. Ticked takes their version; unticked keeps yours.");
                                ui.label(RichText::new(" both changed ").font(md(11.5)).color(t.warn).background_color(t.warn_soft));
                            }
                        });
                    }
                });
                });
                footer(ui, |ui| {
                    let n = st.plan.items.iter().filter(|i| i.take).count();
                    // nothing ticked: nothing to take
                    if ui
                        .add_enabled_ui(n > 0, |ui| btn(ui, &format!("Take {n} change{}", if n == 1 { "" } else { "s" }), Btn::Primary))
                        .inner
                        .clicked()
                    {
                        apply = true;
                    }
                    let cancel = btn(ui, "Cancel", Btn::Secondary).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if btn(ui, "Tick all", Btn::Ghost).clicked() {
                            all = Some(true);
                        }
                        if btn(ui, "Untick all", Btn::Ghost).clicked() {
                            all = Some(false);
                        }
                    });
                    cancel
                })
            },
        );
        if let Some(v) = all {
            diff::take_all(&mut st.plan, v);
        }
        let n = st.plan.items.iter().filter(|i| i.take).count();
        if apply && n > 0 {
            let merged = diff::apply_merge(&self.proj, &st.plan);
            self.checkpoint();
            self.proj = merged;
            self.changed();
            self.notify_undoable(format!(
                "Took {n} change{} from \"{}\"",
                if n == 1 { "" } else { "s" },
                st.other
            ));
            return false;
        }
        !(r.inner || r.closed)
    }

    fn report_dialog(&mut self, ctx: &Context, st: &mut ReportState) -> bool {
        let t = th();
        let mut rebuild = false;
        if st.with_forecast && st.forecast.is_none() && st.pending.is_none() {
            st.pending = Some(start_forecast(&self.proj, Spread::Some, ctx));
        }
        if let Some(job) = &st.pending {
            if let Some(f) = job.result.lock().ok().and_then(|mut s| s.take()) {
                st.forecast = Some(f);
                st.pending = None;
                rebuild = true;
            } else if job.failed.load(Ordering::Relaxed) {
                // go on without it; the report says nothing about odds
                st.pending = None;
                st.with_forecast = false;
                rebuild = true;
                self.status = "The forecast stopped because of a bug in PlanDeck, so the report leaves it out.".into();
            }
        }
        let mut save_pdf = false;
        let mut save_txt = false;
        let mut copy = false;
        let has_baseline = self.proj.tasks.iter().any(|t| t.baseline.is_some());
        let r = dialog(ctx, "report", 680.0, "Status report", Some("Where the plan stands, in words anyone can read. Paste it into an email or chat, or save it as a PDF."), |ui| {
            body(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Compare with").font(rg(14.0)).color(t.ink2));
                    let mut opts: Vec<(Since, &str)> = vec![];
                    let week_label = st.week.as_ref().map(|w| format!("Since {}", w.1));
                    if let Some(l) = &week_label {
                        opts.push((Since::Week, l.as_str()));
                    }
                    if has_baseline {
                        opts.push((Since::Baseline, "Baseline"));
                    }
                    opts.push((Since::Nothing, "Nothing"));
                    if segmented(ui, &mut st.since, &opts) {
                        rebuild = true;
                    }
                    ui.add_space(8.0);
                    if check(ui, &mut st.with_forecast, "Include the forecast").changed() {
                        rebuild = true;
                    }
                });
                let (fill, ink) = match st.report.health {
                    crate::report::Health::OnTrack | crate::report::Health::Done => (t.success_soft, t.success),
                    crate::report::Health::AtRisk => (t.warn_soft, t.warn),
                    crate::report::Health::Behind => (t.danger_soft, t.danger),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("  {}  ", st.report.health.label())).font(sb(13.0)).color(ink).background_color(fill));
                    if let Some(job) = &st.pending {
                        let share = job.done.load(Ordering::Relaxed) as f32 / job.runs.max(1) as f32;
                        ui.add_space(8.0);
                        ui.add(ProgressBar::new(share).desired_width(220.0).text("Working out the forecast…"));
                    }
                });
                Frame::NONE.fill(t.sunken).stroke(Stroke::new(1.0, t.line)).corner_radius(10.0).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 380.0).clamp(180.0, 480.0)).auto_shrink([false, true]).show(ui, |ui| {
                        ui.add(Label::new(RichText::new(st.report.text()).font(rg(13.5)).color(t.ink)).wrap());
                    });
                });
            });
            footer(ui, |ui| {
                let close = btn(ui, "Close", Btn::Secondary).clicked();
                if btn(ui, "Save as PDF…", Btn::Primary).clicked() {
                    save_pdf = true;
                }
                if btn(ui, "Copy text", Btn::Secondary).clicked() {
                    copy = true;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if btn(ui, "Save as text…", Btn::Ghost).clicked() {
                        save_txt = true;
                    }
                });
                close
            })
        });
        if rebuild {
            self.rebuild_report(st);
        }
        if copy {
            ctx.copy_text(st.report.text());
            self.status = "Copied the report. Paste it into an email or chat.".into();
        }
        if save_pdf || save_txt {
            let ext = if save_pdf { "pdf" } else { "txt" };
            let name = format!(
                "{} status {}.{ext}",
                sanitize(&self.proj.name),
                self.today.format("%Y-%m-%d")
            );
            #[cfg(not(target_arch = "wasm32"))]
            let picked = {
                let mut dlg = rfd::FileDialog::new()
                    .set_title("Save the status report")
                    .set_file_name(&name)
                    .add_filter(if save_pdf { "PDF" } else { "Text" }, &[ext]);
                if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
                    dlg = dlg.set_directory(dir);
                }
                dlg.save_file()
            };
            // the browser downloads it
            #[cfg(target_arch = "wasm32")]
            let picked = Some(PathBuf::from(&name));
            if let Some(p) = picked {
                let bytes = if save_pdf {
                    st.report.pdf()
                } else {
                    st.report.text().into_bytes()
                };
                match crate::storage::write(&p, &bytes) {
                    Ok(()) => {
                        self.status = format!(
                            "Saved {}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        )
                    }
                    Err(e) => self.status = format!("Couldn't save the report: {e}"),
                }
            }
        }
        !(r.inner || r.closed)
    }
}

// ---------------------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
fn pick_plan(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter(
            "All project files",
            &["mpp", "mpt", "mpx", "xml", crate::files::NATIVE_EXT],
        )
        .add_filter("Microsoft Project (.mpp)", &["mpp"])
        .add_filter("Project XML (.xml)", &["xml"])
        .add_filter("PlanDeck (.plandeck)", &[crate::files::NATIVE_EXT])
        .pick_file()
}

fn letter(k: usize) -> char {
    (b'A' + k.min(25) as u8) as char
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// One option as a card. Returns `u32::MAX` when the card was clicked, or a task's UID when
/// its name was.
fn fix_card(ui: &mut Ui, k: usize, f: &recovery::Fix, selected: bool, currency: &str) -> Option<u32> {
    let t = th();
    let mut out = None;
    let frame = Frame::NONE
        .fill(if selected { mix(t.accent_soft, t.raised, 0.4) } else { t.raised })
        .stroke(Stroke::new(if selected { 1.5 } else { 1.0 }, if selected { t.accent } else { t.line }))
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(12, 10));
    let r = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let (badge, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            ui.painter().circle_filled(badge.center(), 12.0, if selected { t.accent } else { t.chip });
            ui.painter().text(badge.center(), Align2::CENTER_CENTER, letter(k), sb(13.0), if selected { t.on_accent } else { t.ink2 });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("Done {}", fmt_day(f.finish))).font(sb(15.0)).color(t.ink));
                    if f.meets() {
                        ui.label(RichText::new(" On time ").font(md(12.0)).color(t.success).background_color(t.success_soft));
                    } else {
                        ui.label(RichText::new(format!(" Still {} late ", recovery::days_words(f.late_days))).font(md(12.0)).color(t.warn).background_color(t.warn_soft));
                    }
                    if let Some(c) = f.odds {
                        let col = if c >= 0.7 { t.success } else if c >= 0.4 { t.warn } else { t.danger };
                        ui.label(RichText::new(forecast::odds_words(c)).font(md(13.0)).color(col));
                    }
                    let cost = recovery::cost_words(f.extra_cost, currency);
                    if !cost.is_empty() {
                        ui.label(RichText::new(cost).font(md(13.0)).color(t.ink2));
                    }
                    if !f.title.is_empty() {
                        ui.label(RichText::new(format!(" {} ", f.title)).font(md(12.0)).color(t.accent_ink).background_color(t.accent_soft));
                    }
                });
                for s in &f.steps {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new("•").font(rg(13.5)).color(t.ink3));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(Label::new(RichText::new(format!("{}  ({})", s.what, s.worth())).font(rg(13.5)).color(t.ink)).wrap());
                            ui.add(Label::new(RichText::new(&s.watch).font(rg(12.5)).color(t.ink3)).wrap());
                        });
                    });
                }
            });
        });
    });
    let resp = ui.interact(r.response.rect, Id::new(("fix_card", k)), Sense::click());
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        out = Some(u32::MAX);
    }
    out
}

/// Bars of the tasks whose dates move: before (grey) and after (colour), with the date the
/// goal is needed by.
fn before_after(ui: &mut Ui, now: &Project, after: &Project, by: NaiveDateTime) {
    let t = th();
    type Span = (NaiveDateTime, NaiveDateTime);
    let later: std::collections::HashMap<u32, &crate::model::Task> = after.tasks.iter().map(|b| (b.uid, b)).collect();
    let mut rows: Vec<(String, Span, Span)> = now
        .tasks
        .iter()
        .filter(|x| !x.summary)
        .filter_map(|a| {
            let b = later.get(&a.uid)?;
            (a.start != b.start || a.finish != b.finish).then(|| (a.name.clone(), (a.start, a.finish), (b.start, b.finish)))
        })
        .collect();
    rows.sort_by_key(|r| r.2 .0);
    let more = rows.len().saturating_sub(10);
    rows.truncate(10);
    if rows.is_empty() {
        hint(ui, "No dates move.");
        return;
    }
    let lo = rows.iter().map(|r| r.1 .0.min(r.2 .0)).min().unwrap_or(by).min(by);
    let hi = rows.iter().map(|r| r.1 .1.max(r.2 .1)).max().unwrap_or(by).max(by);
    let span = (hi - lo).num_minutes().max(1) as f32;
    let w = ui.available_width();
    let name_w = (w * 0.32).min(220.0);
    let row_h = 26.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, row_h * rows.len() as f32 + 18.0), Sense::hover());
    let p = ui.painter_at(rect);
    let x0 = rect.left() + name_w + 8.0;
    let x1 = rect.right() - 8.0;
    let x_of = |d: NaiveDateTime| x0 + (x1 - x0) * ((d - lo).num_minutes() as f32 / span);
    for (k, (name, b, a)) in rows.iter().enumerate() {
        let y = rect.top() + 18.0 + k as f32 * row_h;
        let g = crate::modern::trunc(&p, name, rg(13.0), t.ink, name_w);
        p.galley(pos2(rect.left(), y + row_h / 2.0 - g.size().y / 2.0), g, t.ink);
        let bar = |s: NaiveDateTime, f: NaiveDateTime, top: f32, h: f32, col: Color32| {
            let l = x_of(s);
            let r = x_of(f).max(l + 3.0);
            p.rect_filled(Rect::from_min_max(pos2(l, top), pos2(r, top + h)), 3.0, col);
        };
        bar(b.0, b.1, y + 5.0, 6.0, mix(t.ink3, t.raised, 0.45));
        let late = a.1 > by;
        bar(a.0, a.1, y + 13.0, 8.0, if late { t.warn } else { t.accent });
    }
    let xb = x_of(by);
    p.vline(xb, rect.top() + 14.0..=rect.bottom(), Stroke::new(1.5, t.danger));
    // keep the label inside the chart when the line is near an edge
    let align = if xb > rect.right() - 70.0 { Align2::RIGHT_TOP } else if xb < x0 + 70.0 { Align2::LEFT_TOP } else { Align2::CENTER_TOP };
    p.text(pos2(xb, rect.top()), align, format!("needed by {}", by.format("%-d %b")), md(11.5), t.danger);
    if more > 0 {
        hint(ui, &format!("and {more} more tasks"));
    }
}

fn fmt_day(d: NaiveDateTime) -> String {
    d.format("%a %-d %b").to_string()
}

/// "Today 14:32", "Yesterday 09:10", "Mon 3 Mar 16:45".
fn when(d: NaiveDateTime, today: NaiveDate) -> String {
    let days = (today - d.date()).num_days();
    let time = d.format("%H:%M");
    match days {
        0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        2..=6 => format!("{} {time}", d.format("%A")),
        _ if d.date().year_ce() == today.year_ce() => format!("{} {time}", d.format("%a %-d %b")),
        _ => format!("{} {time}", d.format("%-d %b %Y")),
    }
}

use chrono::Datelike;

/// The changes of a comparison, one task per row; returns a task (UID) that was clicked.
fn changes_list(ui: &mut Ui, cmp: &Comparison, now: &Project) -> Option<u32> {
    let t = th();
    let mut clicked = None;
    ui.spacing_mut().item_spacing.y = 3.0;
    for c in &cmp.tasks {
        let (ic, col) = match &c.kind {
            TaskChangeKind::Added => (Icon::Plus, t.success),
            TaskChangeKind::Removed => (Icon::Trash, t.danger),
            TaskChangeKind::Changed(_) => (Icon::Note, t.ink3),
        };
        let lines: Vec<String> = match &c.kind {
            TaskChangeKind::Added => vec!["new".into()],
            TaskChangeKind::Removed => vec!["deleted".into()],
            TaskChangeKind::Changed(f) => {
                let mut l: Vec<String> = f
                    .iter()
                    .map(|x| format!("{}: {} → {}", x.label, x.before, x.after))
                    .collect();
                if c.finish_shift.abs() >= 0.05 {
                    l.push(format!("finishes {}", diff::shift_words(c.finish_shift)));
                } else if c.start_shift.abs() >= 0.05 {
                    l.push(format!("starts {}", diff::shift_words(c.start_shift)));
                }
                l
            }
        };
        // summary tasks that only moved because their subtasks did aren't worth a row
        if c.summary && matches!(&c.kind, TaskChangeKind::Changed(f) if f.is_empty()) {
            continue;
        }
        let resp = ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
            icon(ui.painter(), ic, r.center(), 13.0, col);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let exists = now.index_of_uid(c.uid).is_some();
                let name = ui.add(
                    Label::new(RichText::new(&c.name).font(md(13.5)).color(t.ink)).sense(
                        if exists {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    ),
                );
                let name = if exists {
                    name.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Show this task")
                } else {
                    name
                };
                for l in &lines {
                    let warn = l.contains("later");
                    ui.add(
                        Label::new(RichText::new(l).font(rg(12.5)).color(if warn {
                            t.danger
                        } else {
                            t.ink2
                        }))
                        .wrap(),
                    );
                }
                name.clicked()
            })
            .inner
        });
        if resp.inner {
            clicked = Some(c.uid);
        }
        ui.add_space(4.0);
    }
    for n in &cmp.people_added {
        ui.label(
            RichText::new(format!("+ {n} joined"))
                .font(rg(13.0))
                .color(t.ink2),
        );
    }
    for n in &cmp.people_removed {
        ui.label(
            RichText::new(format!("− {n} left"))
                .font(rg(13.0))
                .color(t.ink2),
        );
    }
    clicked
}

/// Finish dates of the runs as bars per day (or per week for long spreads), with the planned
/// finish and the 80% date marked.
fn histogram(ui: &mut Ui, f: &Forecast) {
    let t = th();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 150.0), Sense::hover());
    let Some(first) = f.finishes.first().map(|d| d.date()) else {
        return;
    };
    let last = f.finishes.last().map(|d| d.date()).unwrap_or(first);
    let lo = first.min(f.planned.date());
    let span = (last - lo).num_days().max(1) + 1;
    let step = if span > 70 { 7 } else { 1 };
    let nb = (span / step + 1) as usize;
    let mut bins = vec![0usize; nb];
    for d in &f.finishes {
        bins[(((d.date() - lo).num_days()) / step) as usize] += 1;
    }
    let max = *bins.iter().max().unwrap_or(&1) as f32;
    let p = ui.painter();
    let chart = Rect::from_min_max(rect.min + vec2(0.0, 14.0), rect.max - vec2(0.0, 20.0));
    p.hline(chart.x_range(), chart.bottom(), Stroke::new(1.0, t.line));
    let bw = chart.width() / nb as f32;
    let p80 = f.percentile(80.0).date();
    let mut hover = None;
    for (k, n) in bins.iter().enumerate() {
        let day = lo + chrono::Duration::days(k as i64 * step);
        let h = (*n as f32 / max) * chart.height();
        let bar = Rect::from_min_max(
            pos2(chart.left() + k as f32 * bw + 1.0, chart.bottom() - h),
            pos2(chart.left() + (k + 1) as f32 * bw - 1.0, chart.bottom()),
        );
        let late = day > f.planned.date();
        let col = if late {
            mix(t.danger, t.raised, 0.35)
        } else {
            t.accent
        };
        p.rect_filled(bar, 2.0, col);
        if resp
            .hover_pos()
            .is_some_and(|m| m.x >= bar.left() - 1.0 && m.x <= bar.right() + 1.0)
        {
            hover = Some((day, *n));
        }
    }
    let xat = |d: NaiveDate| chart.left() + ((d - lo).num_days() as f32 / step as f32 + 0.5) * bw;
    for (d, label, c) in [
        (f.planned.date(), "Planned", t.ink),
        (p80, "80%", t.accent_ink),
    ] {
        let x = xat(d);
        p.vline(x, chart.top() - 4.0..=chart.bottom(), Stroke::new(1.5, c));
        p.text(
            pos2(x + 3.0, chart.top() - 6.0),
            Align2::LEFT_BOTTOM,
            label,
            md(11.0),
            c,
        );
    }
    p.text(
        pos2(chart.left(), chart.bottom() + 4.0),
        Align2::LEFT_TOP,
        lo.format("%-d %b").to_string(),
        rg(11.0),
        t.ink3,
    );
    p.text(
        pos2(chart.right(), chart.bottom() + 4.0),
        Align2::RIGHT_TOP,
        last.format("%-d %b").to_string(),
        rg(11.0),
        t.ink3,
    );
    if let Some((d, n)) = hover {
        let what = if step == 1 {
            d.format("%a %-d %b").to_string()
        } else {
            format!("week of {}", d.format("%-d %b"))
        };
        resp.on_hover_text(format!(
            "{what}: {:.1}% of runs finish then",
            n as f64 * 100.0 / f.finishes.len().max(1) as f64
        ));
    }
}

/// How the planned finish moved over the kept versions; clicking a point picks that version.
fn finish_chart(ui: &mut Ui, versions: &[Version], sel: Option<usize>, pick: &mut Option<usize>) {
    let t = th();
    let pts: Vec<(usize, NaiveDateTime)> = versions
        .iter()
        .enumerate()
        .filter_map(|(k, v)| v.finish.map(|f| (k, f)))
        .collect();
    if pts.len() < 2 {
        return;
    }
    if pts.iter().all(|p| p.1.date() == pts[0].1.date()) {
        hint(ui, &format!("The finish date hasn't moved in these versions: {}.", fmt_day(pts[0].1)));
        ui.add_space(4.0);
        return;
    }
    ui.label(
        RichText::new("How the finish date moved")
            .font(md(12.5))
            .color(t.ink3),
    );
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 70.0), Sense::click());
    let chart = rect.shrink2(vec2(8.0, 10.0));
    let lo = pts.iter().map(|p| p.1).min().unwrap_or_default();
    let hi = pts.iter().map(|p| p.1).max().unwrap_or_default();
    let range = ((hi - lo).num_minutes() as f32).max(1.0);
    let n = versions.len().max(2) as f32 - 1.0;
    let at = |k: usize, f: NaiveDateTime| {
        pos2(
            chart.left() + chart.width() * k as f32 / n,
            chart.bottom() - chart.height() * ((f - lo).num_minutes() as f32 / range),
        )
    };
    let p = ui.painter();
    p.rect_filled(rect, 8.0, t.sunken);
    let line: Vec<Pos2> = pts.iter().map(|(k, f)| at(*k, *f)).collect();
    p.add(epaint::PathShape::line(
        line.clone(),
        Stroke::new(2.0, t.accent),
    ));
    for (i, (k, _)) in pts.iter().enumerate() {
        let s = sel == Some(*k);
        p.circle(
            line[i],
            if s { 5.0 } else { 3.0 },
            if s { t.accent } else { t.raised },
            Stroke::new(1.5, t.accent),
        );
    }
    p.text(
        pos2(rect.right() - 8.0, rect.top() + 4.0),
        Align2::RIGHT_TOP,
        hi.format("%-d %b").to_string(),
        rg(10.5),
        t.ink3,
    );
    p.text(
        pos2(rect.right() - 8.0, rect.bottom() - 4.0),
        Align2::RIGHT_BOTTOM,
        lo.format("%-d %b").to_string(),
        rg(10.5),
        t.ink3,
    );
    if let Some(m) = resp.hover_pos() {
        if let Some((i, (k, f))) = pts.iter().enumerate().min_by(|a, b| {
            (line[a.0].x - m.x)
                .abs()
                .total_cmp(&(line[b.0].x - m.x).abs())
        }) {
            ui.painter()
                .circle_stroke(line[i], 7.0, Stroke::new(1.0, t.accent));
            let resp = resp.clone().on_hover_text(format!(
                "Finish {} ({})",
                f.format("%a %-d %b %Y"),
                versions[*k].saved.format("%-d %b %H:%M")
            ));
            if resp.clicked() {
                *pick = Some(*k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &Context, app: &mut PlanApp, t: f64) {
        let mut frame = eframe::Frame::_new_kittest();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))), time: Some(t), ..Default::default() };
        ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame)).textures_delta.clear();
    }

    #[test]
    fn the_report_opens_at_once_and_adds_the_forecast_when_ready() {
        let ctx = Context::default();
        let mut app = crate::chart::test_app_in(&ctx, crate::perf::big_plan(2));
        app.open_report();
        match &app.dialog {
            Some(Dialog::Report(st)) => assert!(st.forecast.is_none() && st.report.forecast.is_none()),
            _ => panic!("no report"),
        }
        let start = std::time::Instant::now();
        let mut t = 1.0;
        loop {
            frame(&ctx, &mut app, t);
            t += 0.1;
            match &app.dialog {
                Some(Dialog::Report(st)) if st.forecast.is_some() => {
                    assert!(st.pending.is_none() && st.report.forecast.is_some());
                    break;
                }
                Some(Dialog::Report(_)) => {}
                _ => panic!("the report closed"),
            }
            assert!(start.elapsed().as_secs() < 60, "the forecast never came");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn a_bug_in_background_work_is_reported_not_waited_on() {
        let failed = Arc::new(AtomicBool::new(false));
        run_job(failed.clone(), Context::default(), || panic!("on purpose"));
        let start = std::time::Instant::now();
        while !failed.load(Ordering::Relaxed) {
            assert!(start.elapsed().as_secs() < 10, "the bug went unnoticed");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // a forecast nobody waits for any more stops
        let ctx = Context::default();
        let job = start_forecast(&crate::perf::big_plan(40), Spread::Some, &ctx);
        let result = Arc::downgrade(&job.result);
        drop(job);
        let start = std::time::Instant::now();
        while result.strong_count() > 0 {
            assert!(start.elapsed().as_secs() < 10, "the forecast went on");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let fine = Arc::new(AtomicBool::new(false));
        run_job(fine.clone(), Context::default(), || {});
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!fine.load(Ordering::Relaxed));
    }
}
