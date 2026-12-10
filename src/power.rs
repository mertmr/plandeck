//! The windows for the plan-wide tools: odds of finishing on time, the time machine,
//! comparing with another file, merging another copy, and the status report.

use crate::app::*;
use crate::dialogs::{body, btn, check, date_field, dialog, error_banner, footer, hint, input, para, section, segmented, stat, Btn, Dialog};
use crate::diff::{self, Comparison, ItemKind, MergePlan, TaskChangeKind};
use crate::forecast::{self, Forecast, Spread};
use crate::history::Version;
use crate::icons::{draw as icon, Icon};
use crate::model::*;
use crate::modern::{md, rg, sb, trunc};
use crate::recovery::{self, Goal, Rescue};
use crate::report::{Health, Report};
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use egui::*;
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Arc, Mutex};

pub struct BgJob<T> { pub done: Arc<AtomicUsize>, pub runs: usize, pub result: Arc<Mutex<Option<T>>>, pub failed: Arc<AtomicBool> }
pub type Job = BgJob<Forecast>;
pub type RescueJob = BgJob<Rescue>;

impl<T> BgJob<T> {
    fn poll(slot: &mut Option<Self>) -> Option<Result<T, ()>> {
        let j = slot.as_ref()?;
        if let Some(v) = j.result.lock().ok().and_then(|mut s| s.take()) { *slot = None; Some(Ok(v)) }
        else if j.failed.load(Ordering::Relaxed) { *slot = None; Some(Err(())) } else { None }
    }
    fn share(&self) -> f32 { self.done.load(Ordering::Relaxed) as f32 / self.runs.max(1) as f32 }
}

impl<T: Send + 'static> BgJob<T> {
    fn spawn(runs: usize, ctx: &Context, work: impl FnOnce(&dyn Fn(usize) -> bool) -> T + Send + 'static) -> Self {
        let (done, result, failed) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
        let (d2, r2, c2) = (done.clone(), result.clone(), ctx.clone());
        run_job(failed.clone(), ctx.clone(), move || {
            let val = work(&|n: usize| { d2.store(n, Ordering::Relaxed); c2.request_repaint(); Arc::strong_count(&r2) > 1 });
            if let Ok(mut s) = r2.lock() { *s = Some(val); }
            c2.request_repaint();
        });
        Self { done, runs, result, failed }
    }
}

pub struct ForecastState { pub spread: Spread, pub job: Option<Job>, pub result: Option<Forecast>, pub target: String }
pub struct RescueState { pub task: Option<u32>, pub by: String, pub job: Option<RescueJob>, pub result: Option<Rescue>, pub sel: usize, pub error: String }
pub struct HistoryState { pub file: PathBuf, pub versions: Vec<Version>, pub sel: Option<usize>, pub loaded: Option<(String, Project, Comparison)>, pub name: String, pub error: String }
pub struct CompareState { pub other: String, pub path: PathBuf, pub cmp: Comparison }
pub struct MergeState { pub other: String, pub plan: MergePlan, pub base_note: String }
#[derive(Clone, Copy, PartialEq)]
pub enum Since { Week, Baseline, Nothing }
pub struct ReportState { pub since: Since, pub with_forecast: bool, pub report: Report, pub week: Option<(Project, String)>, pub forecast: Option<Forecast>, pub pending: Option<Job> }

const JOB_BUG: &str = "This stopped because of a bug in PlanDeck. Your plan wasn't changed. Try again, or close this window.";

fn run_job(failed: Arc<AtomicBool>, ctx: Context, work: impl FnOnce() + Send + 'static) {
    let go = move || { if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() { failed.store(true, Ordering::Relaxed); ctx.request_repaint(); } };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(go);
    #[cfg(target_arch = "wasm32")]
    go();
}

fn start_forecast(p: &Project, spread: Spread, ctx: &Context) -> Job {
    let (plan, runs) = (p.clone(), forecast::RUNS);
    BgJob::spawn(runs, ctx, move |step| forecast::run(&plan, runs, spread, |s| step((s * runs as f64) as usize)))
}

fn start_rescue(p: &Project, goal: Goal, today: NaiveDate, ctx: &Context) -> RescueJob {
    let (plan, goal) = (p.clone(), goal.as_of(today));
    BgJob::spawn(1000, ctx, move |step| {
        let mut r = recovery::find(&plan, &goal);
        step(150);
        recovery::add_odds(&plan, &mut r, recovery::ODDS_RUNS, |s| { step(150 + (s * 850.0) as usize); });
        r
    })
}

impl PlanApp {
    fn msg(&mut self, title: &str, text: impl Into<String>) { self.dialog = Some(Dialog::Message { title: title.into(), text: text.into() }); }
    fn open_plan_or_msg(&mut self, path: &Path) -> Option<Project> { match crate::cli::open(path) { Ok(p) => Some(p), Err(e) => { self.msg("Couldn't open the file", e); None } } }
    fn reveal_task(&mut self, uid: Option<u32>) -> bool {
        let Some(i) = uid.and_then(|u| self.proj.index_of_uid(u)) else { return false };
        self.actions.push(Action::RevealTask(i)); true
    }

    pub fn open_rescue(&mut self, ctx: &Context) {
        let goal = recovery::default_goal(&self.proj);
        self.dialog = Some(Dialog::Rescue(RescueState { task: goal.task, by: fmt_date_short(goal.by.date()), job: Some(start_rescue(&self.proj, goal, self.today, ctx)), result: None, sel: 0, error: String::new() }));
    }

    pub fn open_forecast(&mut self, ctx: &Context) {
        let spread = Spread::default();
        self.dialog = Some(Dialog::Forecast(ForecastState { spread, job: Some(start_forecast(&self.proj, spread, ctx)), result: None, target: String::new() }));
    }

    pub fn open_history(&mut self) {
        let Some(file) = self.path.clone() else {
            self.msg("Time machine", "Save the plan first. From then on PlanDeck keeps a copy each time it's saved, so you can go back to any earlier version.");
            return;
        };
        if self.dirty && !self.save() { return; }
        let _ = crate::history::record(&file, &self.proj);
        let versions = crate::history::list(&file);
        let mut st = HistoryState { file, sel: None, loaded: None, name: String::new(), error: String::new(), versions };
        if !st.versions.is_empty() { let k = st.versions.len().saturating_sub(2); self.history_select(&mut st, k); }
        self.dialog = Some(Dialog::History(st));
    }

    fn history_select(&self, st: &mut HistoryState, k: usize) {
        st.sel = Some(k); st.error.clear();
        let v = &st.versions[k]; st.name = v.label.clone();
        match crate::history::load(&st.file, &v.id) {
            Ok(old) => { let cmp = diff::compare(&old, &self.proj); st.loaded = Some((v.id.clone(), old, cmp)); }
            Err(e) => { st.loaded = None; st.error = e; }
        }
    }

    pub fn open_compare(&mut self) {
        #[cfg(target_arch = "wasm32")]
        crate::storage::pick_file(crate::app::PLAN_FILES, "compare");
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = pick_plan("Compare with another file") { self.compare_with(path); }
    }

    pub fn compare_with(&mut self, path: PathBuf) {
        if let Some(other) = self.open_plan_or_msg(&path) { self.dialog = Some(Dialog::Compare(CompareState { other: file_name(&path), path, cmp: diff::compare(&other, &self.proj) })); }
    }

    pub fn open_merge(&mut self, path: Option<PathBuf>) {
        #[cfg(target_arch = "wasm32")]
        let Some(path) = path else { crate::storage::pick_file(crate::app::PLAN_FILES, "merge"); return; };
        #[cfg(not(target_arch = "wasm32"))]
        let Some(path) = path.or_else(|| pick_plan("Merge changes from another copy")) else { return; };
        let Some(theirs) = self.open_plan_or_msg(&path) else { return; };
        let mut cands: Vec<Project> = self.path.as_ref().map(|f| crate::history::recent(f, 60)).unwrap_or_default();
        if let Some((_, b)) = &self.mpp_base { let mut b = b.clone(); b.schedule(); cands.push(b); }
        let base = diff::guess_base(&cands, &self.proj, &theirs).cloned();
        let plan = diff::plan_merge(base.as_ref(), &self.proj, &theirs);
        let base_note = (if plan.has_base { "Changes are found by comparing both copies with the version they started from, which PlanDeck kept." }
            else { "PlanDeck doesn't have the version both copies started from, so every difference is listed. Tick the ones to take from their copy." }).to_string();
        let other = file_name(&path);
        if plan.items.is_empty() { self.msg("Nothing to merge", format!("\"{other}\" has no changes your plan doesn't already have.")); return; }
        self.dialog = Some(Dialog::Merge(MergeState { other, plan, base_note }));
    }

    pub fn open_report(&mut self) {
        let week = self.path.as_ref().and_then(|f| crate::cli::week_ago(f));
        let since = if week.is_some() { Since::Week } else if self.proj.tasks.iter().any(|t| t.baseline.is_some()) { Since::Baseline } else { Since::Nothing };
        let mut st = ReportState { since, with_forecast: true, report: Report::build(&self.proj, None, self.today, None), week, forecast: None, pending: None };
        self.rebuild_report(&mut st); self.dialog = Some(Dialog::Report(st));
    }

    fn rebuild_report(&self, st: &mut ReportState) {
        let (fc, mut p) = (st.with_forecast.then_some(st.forecast.as_ref()).flatten(), self.proj.clone());
        let since = match st.since { Since::Week => st.week.as_ref().map(|(o, l)| (o, l.clone())), _ => None };
        if st.since != Since::Baseline { for t in p.tasks.iter_mut() { t.baseline = None; } }
        st.report = Report::build(&p, since, self.today, fc);
    }

    fn restore_version(&mut self, old: &Project, when: &str) {
        self.checkpoint();
        let keep = (self.proj.grid_order.clone(), self.proj.grid_hidden.clone());
        self.proj = old.clone(); (self.proj.grid_order, self.proj.grid_hidden) = keep;
        self.changed(); self.notify_undoable(format!("Went back to the version from {when}"));
    }

    fn baseline_from(&mut self, old: &Project, when: &str) {
        self.checkpoint();
        let mut n = 0;
        for t in self.proj.tasks.iter_mut() { if let Some(o) = old.tasks.iter().find(|o| o.uid == t.uid) { t.baseline = Some((o.start, o.finish)); n += 1; } }
        self.changed(); self.show_baseline = true;
        self.notify_undoable(format!("The baseline is now the plan as it was {when} ({n} tasks)"));
    }

    pub fn show_power_dialog(&mut self, ctx: &Context, d: &mut Dialog) -> bool {
        match d {
            Dialog::Forecast(st) => self.forecast_dialog(ctx, st), Dialog::History(st) => self.history_dialog(ctx, st),
            Dialog::Compare(st) => self.compare_dialog(ctx, st), Dialog::Merge(st) => self.merge_dialog(ctx, st),
            Dialog::Report(st) => self.report_dialog(ctx, st), Dialog::Rescue(st) => self.rescue_dialog(ctx, st),
            _ => true,
        }
    }

    fn forecast_dialog(&mut self, ctx: &Context, st: &mut ForecastState) -> bool {
        if let Some(Ok(f)) = BgJob::poll(&mut st.job) {
            if st.target.is_empty() { st.target = fmt_date_short(f.percentile(80.0).date()); }
            st.result = Some(f);
        }
        let (t, today, mut rerun, mut add_cols, mut reveal) = (th(), self.today, false, false, None);
        let r = dialog(ctx, "forecast", 680.0, "Odds of finishing on time", Some("PlanDeck runs the plan thousands of times with each unfinished task taking a little more or less time, and counts when it finishes."), |ui| {
            body(ui, |ui| scroll_box(ui, None, fit_h(ui, 300.0, 240.0, 560.0), true, |ui| match (&st.result, &st.job) {
                (_, Some(job)) => progress_bar(ui, job.share(), format!("Running the plan {} times…", job.runs)),
                (Some(f), None) => {
                    let chance = f.chance_on_plan();
                    let (col, word) = odds_tone(chance, t);
                    ui.horizontal(|ui| { badge(ui, word, sb(13.0), col, mix(col, t.raised, 0.85)); txt(ui, format!("{} to finish by the planned {}", forecast::odds_words(chance), fmt_day(f.planned)), sb(16.0), t.ink); });
                    ui.add_space(4.0);
                    let w = (ui.available_width() - 24.0) / 3.0;
                    ui.horizontal(|ui| for (cap, pct) in [("Even odds (50%)", 50.0), ("Fairly sure (80%)", 80.0), ("Almost sure (95%)", 95.0)] { stat(ui, w, cap, &fmt_day(f.percentile(pct))); });
                    histogram(ui, f);
                    ui.horizontal(|ui| {
                        txt(ui, "Chance to be done by", rg(14.0), t.ink2); date_field(ui, &mut st.target, "fc_target", today);
                        if let Some(d) = parse_date(&st.target) { txt(ui, forecast::odds_words(f.chance_by(d.and_hms_opt(23, 59, 0).unwrap_or_default())), sb(14.0), t.ink); }
                    });
                    if !f.drivers.is_empty() {
                        section(ui, "What drives the risk", Some("Tasks whose length moves the finish most. Narrow their range, start them sooner or give them more help."));
                        for d in &f.drivers {
                            let resp = ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 3.5, mix(t.danger, t.warn, 1.0 - d.impact as f32));
                                ui.add(Label::new(RichText::new(&d.name).font(md(14.0)).color(t.ink)).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand)
                            });
                            if resp.inner.clicked() { reveal = Some(d.uid); }
                            ui.add_space(-6.0); hint(ui, &format!("      on the critical path in {:.0}% of runs · could take {:.1}–{:.1} days", d.critical * 100.0, d.best_days, d.worst_days));
                        }
                    }
                    if !f.deadlines.is_empty() {
                        section(ui, "Deadlines", None);
                        for d in &f.deadlines { txt(ui, format!("{} by {}: {}", d.name, fmt_day(d.deadline), forecast::odds_words(d.chance)), rg(14.0), t.ink2); }
                    }
                    section(ui, "How sure are the task lengths?", None);
                    hint(ui, &format!("{} of {} unfinished tasks have their own best and worst case. The others are", f.with_range, f.open_tasks));
                    if segmented(ui, &mut st.spread, &[(Spread::Exact, Spread::Exact.label()), (Spread::Some, Spread::Some.label()), (Spread::Lots, Spread::Lots.label())]) { rerun = true; }
                    if !self.proj.custom_fields.iter().any(|c| c.name == forecast::BEST_NAME) {
                        ui.horizontal(|ui| { hint(ui, "Give tasks their own range in two columns that Microsoft Project also shows:"); if btn(ui, "Add Best case / Worst case columns", Btn::Ghost).clicked() { add_cols = true; } });
                    } else { hint(ui, &format!("Type the days into the \"{}\" and \"{}\" columns of the Grid.", forecast::BEST_NAME, forecast::WORST_NAME)); }
                }
                (None, None) => error_banner(ui, JOB_BUG),
            }));
            footer(ui, |ui| btn(ui, "Close", Btn::Primary).clicked())
        });
        if rerun { st.result = None; st.job = Some(start_forecast(&self.proj, st.spread, ctx)); }
        if add_cols {
            self.checkpoint();
            match forecast::ensure_fields(&mut self.proj) {
                Ok(_) => { self.changed(); self.view = View::Grid; self.status = format!("Added the \"{}\" and \"{}\" columns. Type a task's best and worst case in days.", forecast::BEST_NAME, forecast::WORST_NAME); return false; }
                Err(e) => self.status = e,
            }
        }
        if self.reveal_task(reveal) { return false; }
        !(r.inner || r.closed)
    }

    fn rescue_dialog(&mut self, ctx: &Context, st: &mut RescueState) -> bool {
        match BgJob::poll(&mut st.job) { Some(Ok(r)) => { st.result = Some(r); st.sel = 0; } Some(Err(())) => st.error = JOB_BUG.into(), None => {} }
        let (t, today, mut rerun, mut apply, mut forecast, mut ask) = (th(), self.today, false, false, false, false);
        let mut goals: Vec<(Option<u32>, String)> = vec![(None, "The whole project".into())];
        for tk in self.proj.tasks.iter().filter(|x| x.deadline.is_some() || Some(x.uid) == st.task) { goals.push((Some(tk.uid), tk.name.clone())); }
        let r = dialog(ctx, "rescue", 720.0, "Get back on track", Some("PlanDeck follows the tasks that decide the date, tries the changes a project manager would try, and checks each one's odds."), |ui| {
            body(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    txt(ui, "Get", rg(14.0), t.ink2);
                    let (cur, before) = (goals.iter().find(|g| g.0 == st.task).map(|g| g.1.clone()).unwrap_or_default(), st.task);
                    ComboBox::from_id_salt("rescue_goal").selected_text(cur).width(240.0).show_ui(ui, |ui| for (u, name) in &goals { ui.selectable_value(&mut st.task, *u, name); });
                    if st.task != before { if let Some(dl) = st.task.and_then(|u| self.proj.index_of_uid(u)).and_then(|i| self.proj.tasks[i].deadline) { st.by = fmt_date_short(dl.date()); } }
                    txt(ui, "done by", rg(14.0), t.ink2);
                    date_field(ui, &mut st.by, "rescue_by", today);
                    if btn(ui, "Find ways", Btn::Secondary).clicked() { rerun = true; }
                });
                if !st.error.is_empty() { error_banner(ui, &st.error); }
                scroll_box(ui, None, fit_h(ui, 320.0, 240.0, 600.0), true, |ui| match (&st.result, &st.job) {
                    (_, Some(job)) => { let s = job.share(); progress_bar(ui, s, (if s < 0.15 { "Trying changes…" } else { "Working out the odds of each option…" }).into()); }
                    (Some(r), None) => {
                        if let Some(n) = recovery::overdue_note(r.overdue) { error_banner(ui, &n); ui.add_space(4.0); }
                        if let Some(n) = recovery::cut_short_note(r).filter(|_| !r.on_track()) { hint(ui, &n); ui.add_space(4.0); }
                        let odds = r.odds.map(|c| format!(" · {}", forecast::odds_words(c))).unwrap_or_default();
                        if r.on_track() {
                            let spare = diff::work_days(&self.proj, r.finish, r.goal.by);
                            ui.horizontal_wrapped(|ui| { badge(ui, "On track", sb(13.0), t.success, t.success_soft); txt(ui, format!("{} is done {}, with {} to spare{odds}", cap(&r.goal_name), fmt_day(r.finish), recovery::days_words(spare)), sb(15.0), t.ink); });
                            if r.odds.is_some_and(|c| c < 0.8) {
                                hint(ui, "The date is in the plan, but the odds are low. Pick an earlier date to find ways to make more room.");
                                if btn(ui, "See what drives the risk", Btn::Ghost).clicked() { forecast = true; }
                            }
                            return;
                        }
                        ui.horizontal_wrapped(|ui| { badge(ui, &format!("{} late", recovery::days_words(r.late_days)), sb(13.0), t.danger, t.danger_soft); txt(ui, format!("{} is done {}, needed by {}{odds}", cap(&r.goal_name), fmt_day(r.finish), fmt_day(r.goal.by)), sb(15.0), t.ink); });
                        if r.fixes.is_empty() {
                            ui.add_space(8.0); para(ui, "None of the changes PlanDeck can try brings it in. Shorten or take out tasks on the critical path, or agree on a later date.");
                            if let Some(h) = recovery::held_back_note(r) { hint(ui, &h); }
                            return;
                        }
                        if r.none_meets() { ui.add_space(4.0); para(ui, "None of the changes PlanDeck can try gets it done by then. These are the ones that come closest: agree on a later date, or shorten or take out work on the tasks that decide it."); }
                        ui.add_space(4.0);
                        for (k, f) in r.fixes.iter().enumerate() { if fix_card(ui, k, f, k == st.sel, &self.proj.currency) { st.sel = k; } ui.add_space(2.0); }
                        if let Some(f) = r.fixes.get(st.sel) {
                            section(ui, &format!("What moves with option {}", letter(st.sel)), Some("Grey is the plan now, colour is with the changes. The red line is the date."));
                            before_after(ui, &self.proj, &f.plan, r.goal.by);
                        }
                        if let Some(h) = recovery::held_back_note(r) { hint(ui, &h); }
                        hint(ui, &format!("Tried {} changes. Odds come from running each option {} times with tasks taking a little more or less time.", r.tried, recovery::ODDS_RUNS));
                    }
                    _ => {}
                });
            });
            footer(ui, |ui| {
                let can = st.result.as_ref().is_some_and(|r| r.fixes.get(st.sel).is_some());
                if can && btn(ui, &format!("Make option {}'s changes", letter(st.sel)), Btn::Primary).clicked() { apply = true; }
                if !ON_WEB && st.result.as_ref().is_some_and(|r| !r.on_track()) && btn(ui, "Ask Claude", Btn::Secondary).on_hover_text("Ask the Assistant to weigh these options and the changes PlanDeck held back").clicked() { ask = true; }
                btn(ui, "Close", if can { Btn::Secondary } else { Btn::Primary }).clicked()
            })
        });
        if rerun {
            if let Some(d) = parse_date(&st.by) {
                st.error.clear();
                let goal = match st.task.and_then(|u| self.proj.index_of_uid(u)) {
                    Some(i) => Goal::task_by(self.proj.tasks[i].uid, self.proj.task_calendar(&self.proj.tasks[i]).day_end(d)),
                    None => Goal::project_by(&self.proj, d),
                };
                st.result = None; st.job = Some(start_rescue(&self.proj, goal, self.today, ctx));
            } else { st.error = format!("I can't read the date \"{}\".", st.by); }
        }
        if forecast { self.actions.push(Action::ShowForecast); return false; }
        if ask { if let Some(r) = &st.result { self.assistant_ask_rescue(r); return false; } }
        if apply {
            if let Some((r, f)) = st.result.as_ref().and_then(|r| r.fixes.get(st.sel).map(|f| (r, f))) {
                let was = r.finish; self.checkpoint(); recovery::apply_all(&mut self.proj, &f.moves()); self.changed();
                self.notify_undoable(format!("Made option {}'s changes: {} is now done {} (was {})", letter(st.sel), r.goal_name, fmt_day(r.goal.finish_in(&self.proj)), fmt_day(was)));
                return false;
            }
        }
        !(r.inner || r.closed)
    }

    fn history_dialog(&mut self, ctx: &Context, st: &mut HistoryState) -> bool {
        let (t, n, mut pick, mut restore, mut baseline, mut save_name, mut reveal) = (th(), st.versions.len(), None, false, false, false, None);
        let r = dialog(ctx, "history", 860.0, "Time machine", Some("A copy of the plan is kept each time it's saved. Pick one to see what has changed since, or go back to it."), |ui| {
            body(ui, |ui| {
                if n == 0 { para(ui, "No versions kept yet. One is kept each time you save."); return; }
                finish_chart(ui, &st.versions, st.sel, &mut pick);
                let h = fit_h(ui, 420.0, 200.0, 460.0).min((n as f32 * 54.0).max(260.0));
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(280.0);
                        scroll_box(ui, Some("hist_list"), h, false, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for k in (0..n).rev() {
                                let (v, sel) = (&st.versions[k], st.sel == Some(k));
                                let (rect, resp) = ui.allocate_exact_size(vec2(270.0, 52.0), Sense::click());
                                if sel || resp.hovered() { ui.painter().rect_filled(rect, 8.0, if sel { t.accent_soft } else { t.hover }); }
                                let title = if v.label.is_empty() { when(v.saved, self.today) } else { format!("{}  ·  {}", v.label, when(v.saved, self.today)) };
                                let p = ui.painter();
                                p.text(pos2(rect.left() + 10.0, rect.top() + 15.0), Align2::LEFT_CENTER, title, md(13.5), if sel { t.accent_ink } else { t.ink });
                                let g = trunc(p, &v.headline, rg(12.0), t.ink3, rect.width() - 20.0);
                                p.galley(pos2(rect.left() + 10.0, rect.top() + 26.0), g, t.ink3);
                                if !v.label.is_empty() { icon(p, Icon::Flag, pos2(rect.right() - 14.0, rect.top() + 15.0), 12.0, t.accent); }
                                if resp.clicked() { pick = Some(k); }
                                if k + 1 == n { let _ = resp.on_hover_text("The newest version: the plan as last saved"); }
                            }
                        });
                    });
                    let (r, _) = ui.allocate_exact_size(vec2(17.0, h), Sense::hover());
                    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, t.line));
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        error_banner(ui, &st.error);
                        let (Some((_, _, cmp)), Some(k)) = (&st.loaded, st.sel) else { return };
                        let v = &st.versions[k];
                        txt(ui, format!("Since {}", when(v.saved, self.today)), sb(15.0), t.ink);
                        txt(ui, format!("{} tasks, {} done, finishing {}", v.tasks, v.done, v.finish.map(fmt_day).unwrap_or_default()), rg(12.5), t.ink3);
                        ui.add_space(6.0);
                        scroll_box(ui, Some("hist_changes"), h - 150.0, true, |ui| {
                            if cmp.is_empty() { para(ui, "The plan is the same as this version."); } else { reveal = changes_list(ui, cmp, &self.proj).or(reveal); }
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| { ui.add(input(&mut st.name).desired_width(200.0).hint_text("Name this version")); if btn(ui, "Save name", Btn::Secondary).clicked() { save_name = true; } });
                        ui.horizontal(|ui| {
                            if btn(ui, "Go back to this version", Btn::Secondary).on_hover_text("Replace the plan with this version (you can undo it)").clicked() { restore = true; }
                            if btn(ui, "Use its dates as the baseline", Btn::Ghost).on_hover_text("Compare the plan against this version in the Tracking Gantt").clicked() { baseline = true; }
                        });
                    });
                });
            });
            footer(ui, |ui| btn(ui, "Close", Btn::Primary).clicked())
        });
        if let Some(k) = pick { self.history_select(st, k); }
        if save_name { if let Some(k) = st.sel { match crate::history::set_label(&st.file, &st.versions[k].id, &st.name) { Ok(()) => st.versions[k].label = st.name.trim().to_string(), Err(e) => st.error = e } } }
        let label = st.sel.map(|k| when(st.versions[k].saved, self.today).to_lowercase()).unwrap_or_default();
        if restore { if let Some((_, old, _)) = st.loaded.take() { self.restore_version(&old, &label); return false; } }
        if baseline { if let Some((_, old, _)) = &st.loaded { let old = old.clone(); self.baseline_from(&old, &label); return false; } }
        if self.reveal_task(reveal) { return false; }
        !(r.inner || r.closed)
    }

    fn compare_dialog(&mut self, ctx: &Context, st: &mut CompareState) -> bool {
        let (t, mut reveal, mut merge) = (th(), None, false);
        let r = dialog(ctx, "compare", 640.0, &format!("Compared with \"{}\"", st.other), Some(&format!("What's different in your plan from \"{}\".", st.other)), |ui| {
            body(ui, |ui| {
                txt(ui, st.cmp.headline(), sb(15.0), t.ink);
                if let (Some(a), Some(b)) = (st.cmp.finish_before, st.cmp.finish_after) { hint(ui, &format!("Finish: {} in \"{}\", {} in yours", fmt_day(a), st.other, fmt_day(b))); }
                scroll_box(ui, None, fit_h(ui, 320.0, 200.0, 520.0), true, |ui| { if st.cmp.is_empty() { para(ui, "The plans are the same."); } else { reveal = changes_list(ui, &st.cmp, &self.proj); } });
            });
            footer(ui, |ui| {
                let close = btn(ui, "Close", Btn::Primary).clicked();
                if !st.cmp.is_empty() && btn(ui, "Take their changes…", Btn::Secondary).on_hover_text("Merge what they changed into your plan").clicked() { merge = true; }
                close
            })
        });
        if merge { let p = st.path.clone(); self.open_merge(Some(p)); return self.dialog.is_none(); }
        if self.reveal_task(reveal) { return false; }
        !(r.inner || r.closed)
    }

    fn merge_dialog(&mut self, ctx: &Context, st: &mut MergeState) -> bool {
        let (t, mut apply, mut all, conflicts) = (th(), false, None, st.plan.conflicts());
        let sub = format!("{} change{} in \"{}\"{}.", st.plan.items.len(), if st.plan.items.len() == 1 { "" } else { "s" }, st.other,
            if conflicts > 0 { format!(", {conflicts} where you both changed the same thing") } else { String::new() });
        let r = dialog(ctx, "merge", 700.0, "Merge changes from another copy", Some(&sub), |ui| {
            body(ui, |ui| {
                hint(ui, &st.base_note);
                scroll_box(ui, None, fit_h(ui, 340.0, 200.0, 520.0), true, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let mut last = u32::MAX;
                    for it in st.plan.items.iter_mut() {
                        if it.uid != last { ui.add_space(6.0); txt(ui, &it.task, sb(14.0), t.ink); last = it.uid; }
                        let conflict = matches!(it.kind, ItemKind::Conflict | ItemKind::RemoveConflict);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            let label = match it.kind { ItemKind::Conflict => format!("{}  (you: {})", it.describe(), it.mine), _ => it.describe() };
                            let resp = check(ui, &mut it.take, &label);
                            if conflict { let _ = resp.on_hover_text("You both changed this. Ticked takes their version; unticked keeps yours."); badge(ui, "both changed", md(11.5), t.warn, t.warn_soft); }
                        });
                    }
                });
            });
            footer(ui, |ui| {
                let n = st.plan.items.iter().filter(|i| i.take).count();
                if ui.add_enabled_ui(n > 0, |ui| btn(ui, &format!("Take {n} change{}", if n == 1 { "" } else { "s" }), Btn::Primary)).inner.clicked() { apply = true; }
                let cancel = btn(ui, "Cancel", Btn::Secondary).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| { if btn(ui, "Tick all", Btn::Ghost).clicked() { all = Some(true); } if btn(ui, "Untick all", Btn::Ghost).clicked() { all = Some(false); } });
                cancel
            })
        });
        if let Some(v) = all { diff::take_all(&mut st.plan, v); }
        let n = st.plan.items.iter().filter(|i| i.take).count();
        if apply && n > 0 {
            let merged = diff::apply_merge(&self.proj, &st.plan);
            self.checkpoint(); self.proj = merged; self.changed();
            self.notify_undoable(format!("Took {n} change{} from \"{}\"", if n == 1 { "" } else { "s" }, st.other));
            return false;
        }
        !(r.inner || r.closed)
    }

    fn report_dialog(&mut self, ctx: &Context, st: &mut ReportState) -> bool {
        let (t, mut rebuild) = (th(), false);
        if st.with_forecast && st.forecast.is_none() && st.pending.is_none() { st.pending = Some(start_forecast(&self.proj, Spread::Some, ctx)); }
        match BgJob::poll(&mut st.pending) {
            Some(Ok(f)) => { st.forecast = Some(f); rebuild = true; }
            Some(Err(())) => { st.with_forecast = false; rebuild = true; self.status = "The forecast stopped because of a bug in PlanDeck, so the report leaves it out.".into(); }
            None => {}
        }
        let (mut save_pdf, mut save_txt, mut copy, has_baseline) = (false, false, false, self.proj.tasks.iter().any(|t| t.baseline.is_some()));
        let r = dialog(ctx, "report", 680.0, "Status report", Some("Where the plan stands, in words anyone can read. Paste it into an email or chat, or save it as a PDF."), |ui| {
            body(ui, |ui| {
                ui.horizontal(|ui| {
                    txt(ui, "Compare with", rg(14.0), t.ink2);
                    let week_label = st.week.as_ref().map(|w| format!("Since {}", w.1));
                    let mut opts: Vec<(Since, &str)> = vec![];
                    if let Some(l) = &week_label { opts.push((Since::Week, l.as_str())); }
                    if has_baseline { opts.push((Since::Baseline, "Baseline")); }
                    opts.push((Since::Nothing, "Nothing"));
                    if segmented(ui, &mut st.since, &opts) { rebuild = true; }
                    ui.add_space(8.0); if check(ui, &mut st.with_forecast, "Include the forecast").changed() { rebuild = true; }
                });
                let (fill, ink) = match st.report.health { Health::OnTrack | Health::Done => (t.success_soft, t.success), Health::AtRisk => (t.warn_soft, t.warn), Health::Behind => (t.danger_soft, t.danger) };
                ui.horizontal(|ui| {
                    badge(ui, &format!(" {} ", st.report.health.label()), sb(13.0), ink, fill);
                    if let Some(job) = &st.pending { ui.add_space(8.0); ui.add(ProgressBar::new(job.share()).desired_width(220.0).text("Working out the forecast…")); }
                });
                Frame::NONE.fill(t.sunken).stroke(Stroke::new(1.0, t.line)).corner_radius(10.0).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                    ui.set_width(ui.available_width()); scroll_box(ui, None, fit_h(ui, 380.0, 180.0, 480.0), true, |ui| wrap_txt(ui, st.report.text(), rg(13.5), t.ink));
                });
            });
            footer(ui, |ui| {
                let close = btn(ui, "Close", Btn::Secondary).clicked();
                if btn(ui, "Save as PDF…", Btn::Primary).clicked() { save_pdf = true; }
                if btn(ui, "Copy text", Btn::Secondary).clicked() { copy = true; }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| { if btn(ui, "Save as text…", Btn::Ghost).clicked() { save_txt = true; } });
                close
            })
        });
        if rebuild { self.rebuild_report(st); }
        if copy { ctx.copy_text(st.report.text()); self.status = "Copied the report. Paste it into an email or chat.".into(); }
        if save_pdf || save_txt {
            let ext = if save_pdf { "pdf" } else { "txt" };
            let name = format!("{} status {}.{ext}", sanitize(&self.proj.name), self.today.format("%Y-%m-%d"));
            #[cfg(not(target_arch = "wasm32"))]
            let picked = {
                let mut dlg = rfd::FileDialog::new().set_title("Save the status report").set_file_name(&name).add_filter(if save_pdf { "PDF" } else { "Text" }, &[ext]);
                if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) { dlg = dlg.set_directory(dir); }
                dlg.save_file()
            };
            #[cfg(target_arch = "wasm32")]
            let picked = Some(PathBuf::from(&name));
            if let Some(p) = picked {
                let bytes = if save_pdf { st.report.pdf() } else { st.report.text().into_bytes() };
                self.status = match crate::storage::write(&p, &bytes) { Ok(()) => format!("Saved {}", file_name(&p)), Err(e) => format!("Couldn't save the report: {e}") };
            }
        }
        !(r.inner || r.closed)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_plan(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).add_filter("All project files", &["mpp", "mpt", "mpx", "xml", crate::files::NATIVE_EXT])
        .add_filter("Microsoft Project (.mpp)", &["mpp"]).add_filter("Project XML (.xml)", &["xml"]).add_filter("PlanDeck (.plandeck)", &[crate::files::NATIVE_EXT]).pick_file()
}

fn txt(ui: &mut Ui, s: impl AsRef<str>, font: FontId, col: Color32) { ui.label(RichText::new(s.as_ref()).font(font).color(col)); }
fn wrap_txt(ui: &mut Ui, s: impl AsRef<str>, font: FontId, col: Color32) { ui.add(Label::new(RichText::new(s.as_ref()).font(font).color(col)).wrap()); }
fn badge(ui: &mut Ui, text: &str, font: FontId, fg: Color32, bg: Color32) { ui.label(RichText::new(format!(" {text} ")).font(font).color(fg).background_color(bg)); }
fn progress_bar(ui: &mut Ui, share: f32, text: String) { ui.add_space(30.0); ui.add(ProgressBar::new(share).desired_width(ui.available_width()).text(text)); ui.add_space(30.0); }
fn fit_h(ui: &Ui, sub: f32, lo: f32, hi: f32) -> f32 { (ui.ctx().content_rect().height() - sub).clamp(lo, hi) }
fn scroll_box(ui: &mut Ui, id: Option<&str>, max_h: f32, shrink_y: bool, content: impl FnOnce(&mut Ui)) {
    let mut sa = ScrollArea::vertical().max_height(max_h).auto_shrink([false, shrink_y]);
    if let Some(id) = id { sa = sa.id_salt(id); }
    sa.show(ui, content);
}
fn file_name(p: &Path) -> String { p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() }
fn odds_tone(c: f64, t: &crate::theme::Theme) -> (Color32, &'static str) { if c >= 0.7 { (t.success, "Likely") } else if c >= 0.4 { (t.warn, "Uncertain") } else { (t.danger, "Unlikely") } }
fn letter(k: usize) -> char { (b'A' + k.min(25) as u8) as char }
fn fmt_day(d: NaiveDateTime) -> String { d.format("%a %-d %b").to_string() }
fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }
fn when(d: NaiveDateTime, today: NaiveDate) -> String {
    let (days, time) = ((today - d.date()).num_days(), d.format("%H:%M"));
    match days {
        0 => format!("Today {time}"), 1 => format!("Yesterday {time}"), 2..=6 => format!("{} {time}", d.format("%A")),
        _ if d.date().year_ce() == today.year_ce() => format!("{} {time}", d.format("%a %-d %b")), _ => format!("{} {time}", d.format("%-d %b %Y")),
    }
}

fn fix_card(ui: &mut Ui, k: usize, f: &recovery::Fix, selected: bool, currency: &str) -> bool {
    let t = th();
    let frame = Frame::NONE.fill(if selected { mix(t.accent_soft, t.raised, 0.4) } else { t.raised })
        .stroke(Stroke::new(if selected { 1.5 } else { 1.0 }, if selected { t.accent } else { t.line })).corner_radius(10.0).inner_margin(Margin::symmetric(12, 10));
    let r = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let (b, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            ui.painter().circle_filled(b.center(), 12.0, if selected { t.accent } else { t.chip });
            ui.painter().text(b.center(), Align2::CENTER_CENTER, letter(k), sb(13.0), if selected { t.on_accent } else { t.ink2 });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal_wrapped(|ui| {
                    txt(ui, format!("Done {}", fmt_day(f.finish)), sb(15.0), t.ink);
                    if f.meets() { badge(ui, "On time", md(12.0), t.success, t.success_soft); }
                    else { badge(ui, &format!("Still {} late", recovery::days_words(f.late_days)), md(12.0), t.warn, t.warn_soft); }
                    if let Some(c) = f.odds { txt(ui, forecast::odds_words(c), md(13.0), odds_tone(c, t).0); }
                    let cost = recovery::cost_words(f.extra_cost, currency);
                    if !cost.is_empty() { txt(ui, cost, md(13.0), t.ink2); }
                    if !f.title.is_empty() { badge(ui, &f.title, md(12.0), t.accent_ink, t.accent_soft); }
                });
                for s in &f.steps {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0; txt(ui, "•", rg(13.5), t.ink3);
                        ui.vertical(|ui| { ui.spacing_mut().item_spacing.y = 1.0; wrap_txt(ui, format!("{}  ({})", s.what, s.worth()), rg(13.5), t.ink); wrap_txt(ui, &s.watch, rg(12.5), t.ink3); });
                    });
                }
            });
        });
    });
    ui.interact(r.response.rect, Id::new(("fix_card", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn before_after(ui: &mut Ui, now: &Project, after: &Project, by: NaiveDateTime) {
    let t = th();
    let later: std::collections::HashMap<u32, &Task> = after.tasks.iter().map(|b| (b.uid, b)).collect();
    let mut rows: Vec<_> = now.tasks.iter().filter(|x| !x.summary).filter_map(|a| {
        let b = later.get(&a.uid)?;
        (a.start != b.start || a.finish != b.finish).then(|| (a.name.clone(), (a.start, a.finish), (b.start, b.finish)))
    }).collect();
    rows.sort_by_key(|r| r.2 .0);
    let more = rows.len().saturating_sub(10); rows.truncate(10);
    if rows.is_empty() { hint(ui, "No dates move."); return; }
    let (lo, hi) = (rows.iter().map(|r| r.1 .0.min(r.2 .0)).min().unwrap_or(by).min(by), rows.iter().map(|r| r.1 .1.max(r.2 .1)).max().unwrap_or(by).max(by));
    let (span, w, row_h) = ((hi - lo).num_minutes().max(1) as f32, ui.available_width(), 26.0);
    let (name_w, (rect, _)) = ((w * 0.32).min(220.0), ui.allocate_exact_size(vec2(w, row_h * rows.len() as f32 + 18.0), Sense::hover()));
    let (p, x0, x1) = (ui.painter_at(rect), rect.left() + name_w + 8.0, rect.right() - 8.0);
    let x_of = |d: NaiveDateTime| x0 + (x1 - x0) * ((d - lo).num_minutes() as f32 / span);
    for (k, (name, b, a)) in rows.iter().enumerate() {
        let y = rect.top() + 18.0 + k as f32 * row_h;
        let g = trunc(&p, name, rg(13.0), t.ink, name_w);
        p.galley(pos2(rect.left(), y + row_h / 2.0 - g.size().y / 2.0), g, t.ink);
        let bar = |s, f, top, h, col| { let l = x_of(s); p.rect_filled(Rect::from_min_max(pos2(l, top), pos2(x_of(f).max(l + 3.0), top + h)), 3.0, col); };
        bar(b.0, b.1, y + 5.0, 6.0, mix(t.ink3, t.raised, 0.45)); bar(a.0, a.1, y + 13.0, 8.0, if a.1 > by { t.warn } else { t.accent });
    }
    let xb = x_of(by);
    p.vline(xb, rect.top() + 14.0..=rect.bottom(), Stroke::new(1.5, t.danger));
    let align = if xb > rect.right() - 70.0 { Align2::RIGHT_TOP } else if xb < x0 + 70.0 { Align2::LEFT_TOP } else { Align2::CENTER_TOP };
    p.text(pos2(xb, rect.top()), align, format!("needed by {}", by.format("%-d %b")), md(11.5), t.danger);
    if more > 0 { hint(ui, &format!("and {more} more tasks")); }
}

fn changes_list(ui: &mut Ui, cmp: &Comparison, now: &Project) -> Option<u32> {
    let (t, mut clicked) = (th(), None);
    ui.spacing_mut().item_spacing.y = 3.0;
    for c in &cmp.tasks {
        if c.summary && matches!(&c.kind, TaskChangeKind::Changed(f) if f.is_empty()) { continue; }
        let (ic, col) = match &c.kind { TaskChangeKind::Added => (Icon::Plus, t.success), TaskChangeKind::Removed => (Icon::Trash, t.danger), TaskChangeKind::Changed(_) => (Icon::Note, t.ink3) };
        let lines: Vec<String> = match &c.kind {
            TaskChangeKind::Added => vec!["new".into()], TaskChangeKind::Removed => vec!["deleted".into()],
            TaskChangeKind::Changed(f) => {
                let mut l: Vec<String> = f.iter().map(|x| format!("{}: {} → {}", x.label, x.before, x.after)).collect();
                if c.finish_shift.abs() >= 0.05 { l.push(format!("finishes {}", diff::shift_words(c.finish_shift))); }
                else if c.start_shift.abs() >= 0.05 { l.push(format!("starts {}", diff::shift_words(c.start_shift))); }
                l
            }
        };
        let resp = ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
            icon(ui.painter(), ic, r.center(), 13.0, col);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let exists = now.index_of_uid(c.uid).is_some();
                let mut name = ui.add(Label::new(RichText::new(&c.name).font(md(13.5)).color(t.ink)).sense(if exists { Sense::click() } else { Sense::hover() }));
                if exists { name = name.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Show this task"); }
                for l in &lines { wrap_txt(ui, l, rg(12.5), if l.contains("later") { t.danger } else { t.ink2 }); }
                name.clicked()
            }).inner
        });
        if resp.inner { clicked = Some(c.uid); }
        ui.add_space(4.0);
    }
    for n in &cmp.people_added { txt(ui, format!("+ {n} joined"), rg(13.0), t.ink2); }
    for n in &cmp.people_removed { txt(ui, format!("− {n} left"), rg(13.0), t.ink2); }
    clicked
}

fn histogram(ui: &mut Ui, f: &Forecast) {
    let (t, (rect, resp)) = (th(), ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::hover()));
    let Some(first) = f.finishes.first().map(|d| d.date()) else { return };
    let (last, lo) = (f.finishes.last().map(|d| d.date()).unwrap_or(first), first.min(f.planned.date()));
    let span = (last - lo).num_days().max(1) + 1;
    let step = if span > 70 { 7 } else { 1 };
    let nb = (span / step + 1) as usize;
    let mut bins = vec![0usize; nb];
    for d in &f.finishes { bins[(((d.date() - lo).num_days()) / step) as usize] += 1; }
    let (max, p, chart) = (*bins.iter().max().unwrap_or(&1) as f32, ui.painter(), Rect::from_min_max(rect.min + vec2(0.0, 14.0), rect.max - vec2(0.0, 20.0)));
    p.hline(chart.x_range(), chart.bottom(), Stroke::new(1.0, t.line));
    let (bw, mut hover) = (chart.width() / nb as f32, None);
    for (k, n) in bins.iter().enumerate() {
        let (day, h) = (lo + chrono::Duration::days(k as i64 * step), (*n as f32 / max) * chart.height());
        let bar = Rect::from_min_max(pos2(chart.left() + k as f32 * bw + 1.0, chart.bottom() - h), pos2(chart.left() + (k + 1) as f32 * bw - 1.0, chart.bottom()));
        p.rect_filled(bar, 2.0, if day > f.planned.date() { mix(t.danger, t.raised, 0.35) } else { t.accent });
        if resp.hover_pos().is_some_and(|m| m.x >= bar.left() - 1.0 && m.x <= bar.right() + 1.0) { hover = Some((day, *n)); }
    }
    let xat = |d: NaiveDate| chart.left() + ((d - lo).num_days() as f32 / step as f32 + 0.5) * bw;
    for (d, label, c) in [(f.planned.date(), "Planned", t.ink), (f.percentile(80.0).date(), "80%", t.accent_ink)] {
        let x = xat(d); p.vline(x, chart.top() - 4.0..=chart.bottom(), Stroke::new(1.5, c)); p.text(pos2(x + 3.0, chart.top() - 6.0), Align2::LEFT_BOTTOM, label, md(11.0), c);
    }
    p.text(pos2(chart.left(), chart.bottom() + 4.0), Align2::LEFT_TOP, lo.format("%-d %b").to_string(), rg(11.0), t.ink3);
    p.text(pos2(chart.right(), chart.bottom() + 4.0), Align2::RIGHT_TOP, last.format("%-d %b").to_string(), rg(11.0), t.ink3);
    if let Some((d, n)) = hover {
        let what = if step == 1 { d.format("%a %-d %b").to_string() } else { format!("week of {}", d.format("%-d %b")) };
        resp.on_hover_text(format!("{what}: {:.1}% of runs finish then", n as f64 * 100.0 / f.finishes.len().max(1) as f64));
    }
}

fn finish_chart(ui: &mut Ui, versions: &[Version], sel: Option<usize>, pick: &mut Option<usize>) {
    let t = th();
    let pts: Vec<_> = versions.iter().enumerate().filter_map(|(k, v)| v.finish.map(|f| (k, f))).collect();
    if pts.len() < 2 { return; }
    if pts.iter().all(|p| p.1.date() == pts[0].1.date()) { hint(ui, &format!("The finish date hasn't moved in these versions: {}.", fmt_day(pts[0].1))); ui.add_space(4.0); return; }
    txt(ui, "How the finish date moved", md(12.5), t.ink3);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 70.0), Sense::click());
    let (chart, lo, hi) = (rect.shrink2(vec2(8.0, 10.0)), pts.iter().map(|p| p.1).min().unwrap_or_default(), pts.iter().map(|p| p.1).max().unwrap_or_default());
    let (range, n) = (((hi - lo).num_minutes() as f32).max(1.0), versions.len().max(2) as f32 - 1.0);
    let line: Vec<Pos2> = pts.iter().map(|(k, f)| pos2(chart.left() + chart.width() * *k as f32 / n, chart.bottom() - chart.height() * ((*f - lo).num_minutes() as f32 / range))).collect();
    let p = ui.painter(); p.rect_filled(rect, 8.0, t.sunken); p.add(epaint::PathShape::line(line.clone(), Stroke::new(2.0, t.accent)));
    for (i, (k, _)) in pts.iter().enumerate() { let s = sel == Some(*k); p.circle(line[i], if s { 5.0 } else { 3.0 }, if s { t.accent } else { t.raised }, Stroke::new(1.5, t.accent)); }
    p.text(pos2(rect.right() - 8.0, rect.top() + 4.0), Align2::RIGHT_TOP, hi.format("%-d %b").to_string(), rg(10.5), t.ink3);
    p.text(pos2(rect.right() - 8.0, rect.bottom() - 4.0), Align2::RIGHT_BOTTOM, lo.format("%-d %b").to_string(), rg(10.5), t.ink3);
    if let Some((i, (k, f))) = resp.hover_pos().and_then(|m| pts.iter().enumerate().min_by(|a, b| (line[a.0].x - m.x).abs().total_cmp(&(line[b.0].x - m.x).abs()))) {
        ui.painter().circle_stroke(line[i], 7.0, Stroke::new(1.0, t.accent));
        if resp.clone().on_hover_text(format!("Finish {} ({})", f.format("%a %-d %b %Y"), versions[*k].saved.format("%-d %b %H:%M"))).clicked() { *pick = Some(*k); }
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
        let (ctx, mut t, start) = (Context::default(), 1.0, std::time::Instant::now());
        let mut app = crate::chart::test_app_in(&ctx, crate::perf::big_plan(2));
        app.open_report();
        match &app.dialog { Some(Dialog::Report(st)) => assert!(st.forecast.is_none() && st.report.forecast.is_none()), _ => panic!("no report") }
        loop {
            frame(&ctx, &mut app, t); t += 0.1;
            match &app.dialog {
                Some(Dialog::Report(st)) if st.forecast.is_some() => { assert!(st.pending.is_none() && st.report.forecast.is_some()); break; }
                Some(Dialog::Report(_)) => {}
                _ => panic!("the report closed"),
            }
            assert!(start.elapsed().as_secs() < 60, "the forecast never came");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    #[test]
    fn a_bug_in_background_work_is_reported_not_waited_on() {
        let (failed, start) = (Arc::new(AtomicBool::new(false)), std::time::Instant::now());
        run_job(failed.clone(), Context::default(), || panic!("on purpose"));
        while !failed.load(Ordering::Relaxed) { assert!(start.elapsed().as_secs() < 10, "the bug went unnoticed"); std::thread::sleep(std::time::Duration::from_millis(5)); }
        let job = start_forecast(&crate::perf::big_plan(40), Spread::Some, &Context::default());
        let (result, start) = (Arc::downgrade(&job.result), std::time::Instant::now());
        drop(job);
        while result.strong_count() > 0 { assert!(start.elapsed().as_secs() < 10, "the forecast went on"); std::thread::sleep(std::time::Duration::from_millis(5)); }
        let fine = Arc::new(AtomicBool::new(false));
        run_job(fine.clone(), Context::default(), || {});
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!fine.load(Ordering::Relaxed));
    }
}
