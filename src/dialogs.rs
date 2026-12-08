//! Dialog windows: Task Information, Project Information, Change Working Time, messages.

use crate::app::*;
use crate::model::*;
use chrono::NaiveDate;
use std::collections::HashMap;
use egui::*;

pub enum Dialog {
    TaskInfo(TaskInfoState),
    ProjectInfo(ProjectInfoState),
    WorkingTime(WorkingTimeState),
    Message { title: String, text: String },
    /// `why`: why it couldn't be saved on its own (a failed save on the way out).
    ConfirmDiscard { then: Action, why: Option<String> },
    About,
    /// The browser version suggests the desktop app (on its first launch, or from the menu).
    GetDesktop,
    Forecast(crate::power::ForecastState),
    History(crate::power::HistoryState),
    Compare(crate::power::CompareState),
    Merge(crate::power::MergeState),
    Report(crate::power::ReportState),
    Rescue(crate::power::RescueState),
    /// "Save as" in the browser: a file name and a format, then the file downloads.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    /// `then` runs once it is saved (what "Save changes?" was asked for).
    SaveAs { name: String, ext: &'static str, then: Option<Action> },
    /// Name the current Grid filters, sort and grouping so they can be applied again.
    SaveView { name: String, error: String },
    /// A link that opens a copy of the plan in the browser, ready to copy.
    ShareLink { link: String, copied: bool },
}

#[derive(Clone)]
pub struct PredRow {
    pub id: String,
    pub kind: LinkType,
    pub lag: String,
}

/// One assignment row in Task Information.
#[derive(Clone)]
pub struct AsgRow {
    pub res: u32,
    pub units: String,
    pub work: String,
    /// The work as shown when the dialog opened (to tell whether it was edited).
    pub orig_work: String,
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
    pub actual_start: String,
    pub actual_finish: String,
    pub priority: String,
    pub manual: bool,
    pub milestone: bool,
    pub summary: bool,
    pub ctype: ConstraintType,
    pub cdate: String,
    pub deadline: String,
    pub calendar: Option<u32>,
    pub ignore_res_cal: bool,
    pub task_type: TaskType,
    pub effort_driven: bool,
    pub preds: Vec<PredRow>,
    pub asg: Vec<AsgRow>,
    pub notes: String,
    pub error: String,
    orig: (String, String, String, u8, String, String, ConstraintType, String),
}

fn opt_dt(v: Option<chrono::NaiveDateTime>) -> String {
    v.map(fmt_datetime).unwrap_or_else(|| "NA".into())
}

/// Read a date (with an optional time) typed in a dialog; "NA" or nothing means no date. A date
/// without a time takes the start or the end of that working day.
fn read_dt(s: &str, cal: &Cal, end_of_day: bool, what: &str) -> Result<Option<chrono::NaiveDateTime>, String> {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") {
        return Ok(None);
    }
    match parse_datetime(t) {
        Some((d, Some(time))) => Ok(Some(d.and_time(time))),
        Some((d, None)) => Ok(Some(if end_of_day { cal.day_end(d) } else { cal.day_start(d) })),
        None => Err(format!("The {what} isn't a date I can read (e.g. 2026-12-07 or 2026-12-07 13:00).")),
    }
}

fn units_text(p: &Project, res: u32, units: f64) -> String {
    match p.res_by_uid(res).map(|r| r.kind) {
        Some(ResKind::Material) => fmt_num(units),
        _ => fmt_units(units),
    }
}

impl TaskInfoState {
    pub fn from_task(p: &Project, i: usize) -> TaskInfoState {
        let t = &p.tasks[i];
        let dur = p.fmt_dur(t.duration);
        let start = fmt_date_short(t.start.date());
        let finish = fmt_date_short(t.finish.date());
        let cdate = t.constraint.map(fmt_datetime).unwrap_or_default();
        TaskInfoState {
            idx: i,
            uid: t.uid,
            tab: 0,
            name: t.name.clone(),
            dur: dur.clone(),
            start: start.clone(),
            finish: finish.clone(),
            pct: t.percent,
            actual_start: opt_dt(t.actual_start),
            actual_finish: opt_dt(t.actual_finish),
            priority: t.priority.to_string(),
            manual: t.mode == TaskMode::Manual,
            milestone: t.is_milestone(),
            summary: t.summary,
            ctype: t.constraint_kind(),
            cdate: cdate.clone(),
            deadline: opt_dt(t.deadline),
            calendar: t.calendar,
            ignore_res_cal: t.ignore_resource_calendar,
            task_type: t.task_type,
            effort_driven: t.effort_driven,
            preds: t
                .preds
                .iter()
                .filter_map(|l| {
                    let idx = p.index_of_uid(l.pred)?;
                    Some(PredRow { id: (idx + 1).to_string(), kind: l.kind, lag: p.fmt_lag(l.lag).trim_start_matches('+').to_string() })
                })
                .collect(),
            asg: t
                .assignments
                .iter()
                .map(|a| {
                    let work = if p.res_by_uid(a.res).map_or(true, |r| r.kind == ResKind::Work) { fmt_work(a.work) } else { String::new() };
                    AsgRow { res: a.res, units: units_text(p, a.res, a.units), work: work.clone(), orig_work: work }
                })
                .collect(),
            notes: t.notes.clone(),
            error: String::new(),
            orig: (dur, start, finish, t.percent, opt_dt(t.actual_start), opt_dt(t.actual_finish), t.constraint_kind(), cdate),
        }
    }
}

pub struct ProjectInfoState {
    pub name: String,
    pub manager: String,
    pub start: String,
    pub status_date: String,
    pub calendar: u32,
    pub currency: String,
    pub error: String,
}

impl ProjectInfoState {
    pub fn from(p: &Project) -> ProjectInfoState {
        ProjectInfoState {
            name: p.name.clone(),
            manager: p.manager.clone(),
            start: fmt_date_short(p.start),
            status_date: p.status_date.map(fmt_date_short).unwrap_or_else(|| "NA".into()),
            calendar: p.calendar_uid,
            currency: p.currency.clone(),
            error: String::new(),
        }
    }
}

/// An exception row being edited.
#[derive(Clone)]
pub struct ExRow {
    pub name: String,
    pub from: String,
    pub to: String,
    /// Working times; empty = nonworking.
    pub times: String,
}

pub struct WorkingTimeState {
    /// Working copy of all calendars.
    pub cals: Vec<WorkCalendar>,
    pub project_cal: u32,
    /// Calendar shown.
    pub cur: u32,
    /// Work week being edited: 0 = as the base calendar, 1 = nonworking, 2 = working times.
    pub week_mode: [u8; 7],
    pub week_text: [String; 7],
    pub base: Option<u32>,
    pub rows: Vec<ExRow>,
    pub new_name: String,
    pub new_copy: bool,
    pub hours_day: String,
    pub hours_week: String,
    pub days_month: String,
    pub error: String,
}

const DAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

impl WorkingTimeState {
    pub fn from(p: &Project) -> WorkingTimeState {
        let mut st = WorkingTimeState {
            cals: p.calendars.clone(),
            project_cal: p.calendar_uid,
            cur: p.calendar_uid,
            week_mode: [0; 7],
            week_text: Default::default(),
            base: None,
            rows: vec![],
            new_name: String::new(),
            new_copy: true,
            hours_day: fmt_num(p.minutes_per_day as f64 / 60.0),
            hours_week: fmt_num(p.minutes_per_week as f64 / 60.0),
            days_month: p.days_per_month.to_string(),
            error: String::new(),
        };
        st.load(p.calendar_uid);
        st
    }

    /// Show calendar `uid` in the editor.
    fn load(&mut self, uid: u32) {
        let Some(c) = self.cals.iter().find(|c| c.uid == uid).cloned() else { return };
        self.cur = uid;
        self.base = c.base;
        for d in 0..7 {
            match &c.week[d] {
                None => {
                    self.week_mode[d] = 0;
                    let resolved = Cal::resolve(&self.cals, uid);
                    let day = chrono::NaiveDate::from_ymd_opt(2001, 1, 7).unwrap() + chrono::Duration::days(d as i64); // a Sunday + d
                    self.week_text[d] = crate::calendar::fmt_periods(resolved.periods(day)).replace('–', "-");
                }
                Some(p) if p.is_empty() => {
                    self.week_mode[d] = 1;
                    self.week_text[d] = "08:00-12:00, 13:00-17:00".into();
                }
                Some(p) => {
                    self.week_mode[d] = 2;
                    self.week_text[d] = crate::calendar::fmt_periods(p).replace('–', "-");
                }
            }
        }
        self.rows = c
            .exceptions
            .iter()
            .map(|e| ExRow {
                name: e.name.clone(),
                from: fmt_date_short(e.from),
                to: fmt_date_short(e.to),
                times: if e.working() { crate::calendar::fmt_periods(&e.periods).replace('–', "-") } else { String::new() },
            })
            .collect();
    }

    /// Put the editor's contents back into the calendar being shown.
    fn store(&mut self) -> Result<(), String> {
        let mut week: [Option<Periods>; 7] = Default::default();
        for d in 0..7 {
            week[d] = match self.week_mode[d] {
                0 if self.base.is_some() => None,
                0 | 2 => {
                    let p = crate::calendar::parse_periods(&self.week_text[d]).ok_or_else(|| format!("{}: the working times can't be read. Write them like 08:00-12:00, 13:00-17:00.", DAY_NAMES[d]))?;
                    if p.is_empty() {
                        return Err(format!("{}: enter working times, or mark the day nonworking.", DAY_NAMES[d]));
                    }
                    Some(p)
                }
                _ => Some(vec![]),
            };
        }
        if week.iter().all(|w| w.as_ref().is_some_and(|p| p.is_empty())) {
            return Err("A calendar needs at least one working day.".into());
        }
        let mut exceptions = vec![];
        for r in &self.rows {
            let from = parse_date(&r.from).ok_or_else(|| format!("Exception '{}': the start date can't be read.", r.name))?;
            let to = if r.to.trim().is_empty() { from } else { parse_date(&r.to).ok_or_else(|| format!("Exception '{}': the finish date can't be read.", r.name))? };
            if to < from {
                return Err(format!("Exception '{}' finishes before it starts.", r.name));
            }
            let periods = crate::calendar::parse_periods(&r.times).ok_or_else(|| format!("Exception '{}': the working times can't be read.", r.name))?;
            exceptions.push(CalException { name: r.name.trim().to_string(), from, to, periods });
        }
        exceptions.sort_by_key(|e| e.from);
        let base = self.base;
        let cur = self.cur;
        if let Some(c) = self.cals.iter_mut().find(|c| c.uid == cur) {
            c.week = week;
            c.exceptions = exceptions;
            c.base = base;
        }
        Ok(())
    }
}
// ---------------------------------------------------------------------------------------
// Dialog kit: one look for every dialog. A dialog is a card with a header (title, optional
// subtitle, close button), a padded body and a tinted footer holding the buttons on the
// right. Fields line up on a fixed label column and every control is ROW_H tall.
// ---------------------------------------------------------------------------------------

use crate::icons::{draw as icon, Icon};
use crate::modern::{display, md, rg, sb};

/// Side padding of the dialog card.
pub(crate) const PAD: f32 = 24.0;
/// Width of the label column in forms.
const LABEL_W: f32 = 128.0;
/// Height of text boxes, drop-downs and buttons inside dialogs.
const ROW_H: f32 = 32.0;

/// What a dialog's contents returned, and whether the user closed it (Esc, the close
/// button or a click outside).
pub(crate) struct Shown<R> {
    pub inner: R,
    pub closed: bool,
}

/// The screen is phone-sized: dialogs fill its width and put labels above their controls.
pub(crate) fn narrow(ctx: &Context) -> bool {
    ctx.content_rect().width() < crate::modern::COMPACT_W
}

/// Show a dialog card `width` points wide (narrower on small windows).
pub(crate) fn dialog<R>(ctx: &Context, id: &str, width: f32, title: &str, subtitle: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> Shown<R> {
    let t = th();
    let screen = ctx.content_rect();
    let margin = if narrow(ctx) { 16.0 } else { 48.0 };
    let width = width.min(screen.width() - margin).max(280.0f32.min(screen.width() - margin));
    let mut x_clicked = false;
    let frame = Frame::NONE
        .fill(t.raised)
        .stroke(Stroke::new(1.0, if t.dark { t.line_strong } else { t.line }))
        .corner_radius(14.0)
        .shadow(epaint::Shadow { offset: [0, 20], blur: 56, spread: 0, color: Color32::from_black_alpha(if t.dark { 170 } else { 46 }) });
    let r = Modal::new(Id::new(id)).backdrop_color(Color32::from_black_alpha(if t.dark { 150 } else { 72 })).frame(frame).show(ctx, |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        // Header
        Frame::NONE.inner_margin(Margin { left: PAD as i8, right: 14, top: 20, bottom: 14 }).show(ui, |ui| {
            ui.set_width(width - PAD - 14.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(width - PAD - 14.0 - 40.0);
                    ui.label(RichText::new(title).font(display(19.0)).color(t.ink));
                    if let Some(s) = subtitle {
                        ui.add_space(4.0);
                        ui.label(RichText::new(s).font(rg(13.0)).color(t.ink2));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                    let resp = resp.on_hover_text("Close (Esc)");
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 7.0, t.hover);
                    }
                    icon(ui.painter(), Icon::Close, rect.center(), 14.0, if resp.hovered() { t.ink } else { t.ink3 });
                    if resp.clicked() {
                        x_clicked = true;
                    }
                });
            });
        });
        add(ui)
    });
    Shown { closed: r.should_close() || x_clicked, inner: r.inner }
}

/// The padded middle of a dialog. Controls inside are ROW_H tall.
pub(crate) fn body<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let w = ui.max_rect().width();
    Frame::NONE
        .inner_margin(Margin { left: PAD as i8, right: PAD as i8, top: 2, bottom: 20 })
        .show(ui, |ui| {
            ui.set_width(w - 2.0 * PAD);
            let s = ui.spacing_mut();
            s.item_spacing = vec2(8.0, 10.0);
            s.interact_size.y = ROW_H;
            s.button_padding = vec2(12.0, 6.0);
            s.combo_height = 320.0;
            add(ui)
        })
        .inner
}

/// The button bar at the bottom: buttons are laid out right to left, so add the main
/// button first.
pub(crate) fn footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = th();
    let w = ui.max_rect().width();
    let r = Frame::NONE
        .fill(if t.dark { mix(t.raised, t.bg, 0.35) } else { t.sunken })
        .corner_radius(CornerRadius { nw: 0, ne: 0, sw: 14, se: 14 })
        .inner_margin(Margin::symmetric(PAD as i8, 14))
        .show(ui, |ui| {
            ui.set_width(w - 2.0 * PAD);
            ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
            ui.with_layout(Layout::right_to_left(Align::Center), add).inner
        });
    let top = r.response.rect;
    ui.painter().hline(top.x_range(), top.top(), Stroke::new(1.0, t.line));
    r.inner
}

/// A form row: a label in the label column, then the controls.
fn field(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    if narrow(ui.ctx()) {
        // on a phone the label goes above the control, which gets the whole width
        if !label.is_empty() {
            ui.label(RichText::new(label).font(md(13.0)).color(th().ink2));
            ui.add_space(-4.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            add(ui);
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(LABEL_W, ROW_H), Sense::hover());
        if !label.is_empty() {
            let g = crate::modern::trunc(ui.painter(), label, md(13.5), th().ink2, LABEL_W - 12.0);
            ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, th().ink2);
        }
        add(ui);
    });
}

/// A grey hint after a control.
pub(crate) fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(rg(12.5)).color(th().ink3));
}

/// Paragraph text in a dialog.
pub(crate) fn para(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(rg(14.0)).color(th().ink2));
}

/// A section heading inside a dialog body, with an optional one-line description.
pub(crate) fn section(ui: &mut Ui, title: &str, desc: Option<&str>) {
    ui.add_space(6.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, th().line));
    ui.add_space(12.0);
    ui.label(RichText::new(title).font(sb(14.0)).color(th().ink));
    if let Some(d) = desc {
        ui.add_space(-6.0);
        ui.label(RichText::new(d).font(rg(12.5)).color(th().ink3));
    }
}

/// A column heading in a dialog table.
fn col_head(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(md(12.0)).color(th().ink3));
}

/// A single-line text box, ROW_H tall.
pub(crate) fn input(text: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(text).font(rg(14.0)).margin(Margin::symmetric(10, 0)).min_size(vec2(0.0, ROW_H)).vertical_align(Align::Center)
}

/// A text box of a fixed width, for table cells (a grid may not offer enough room
/// otherwise and squeeze it).
fn cell(text: &mut String, w: f32) -> TextEdit<'_> {
    input(text).desired_width(w).min_size(vec2(w, ROW_H))
}

/// A red notice for a validation problem.
pub(crate) fn error_banner(ui: &mut Ui, text: &str) {
    if text.is_empty() {
        return;
    }
    let t = th();
    Frame::NONE.fill(t.danger_soft).corner_radius(8.0).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icon(ui.painter(), Icon::Alert, r.center(), 15.0, t.danger);
            ui.label(RichText::new(text).font(md(13.5)).color(t.danger));
        });
    });
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Btn {
    Primary,
    Secondary,
    /// Text-only button for in-form actions ("Add exception").
    Ghost,
}

/// A dialog button.
pub(crate) fn btn(ui: &mut Ui, label: &str, kind: Btn) -> Response {
    let t = th();
    let font = md(14.0);
    let g = ui.painter().layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let w = match kind {
        Btn::Ghost => g.size().x + 20.0,
        _ => (g.size().x + 32.0).max(84.0),
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H + 2.0), Sense::click());
    let hov = resp.hovered() && ui.is_enabled();
    let (fill, stroke, ink) = match kind {
        Btn::Primary => (if hov { t.accent_hover } else { t.accent }, Stroke::NONE, t.on_accent),
        Btn::Secondary => (if hov { t.hover } else { t.surface }, Stroke::new(1.0, if hov { mix(t.line_strong, t.ink3, 0.4) } else { t.line_strong }), t.ink),
        Btn::Ghost => (if hov { t.accent_soft } else { Color32::TRANSPARENT }, Stroke::NONE, t.accent_ink),
    };
    let p = ui.painter();
    p.rect(rect, 8.0, fill, stroke, StrokeKind::Inside);
    p.galley(rect.center() - g.size() / 2.0, g, ink);
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), 10.0, Stroke::new(2.0, mix(t.accent, t.raised, 0.5)), StrokeKind::Outside);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A small square icon button (row delete and similar).
fn icon_btn(ui: &mut Ui, ic: Icon, tip: &str) -> Response {
    let t = th();
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let hov = resp.hovered();
    if hov {
        ui.painter().rect_filled(rect, 7.0, if ic == Icon::Trash || ic == Icon::Close { t.danger_soft } else { t.hover });
    }
    let c = if hov && (ic == Icon::Trash || ic == Icon::Close) { t.danger } else if hov { t.ink } else { t.ink3 };
    icon(ui.painter(), ic, rect.center(), 14.0, c);
    resp.on_hover_text(tip)
}

/// A checkbox drawn in the app's style (filled accent box when on).
pub(crate) fn check(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let t = th();
    let g = ui.painter().layout_no_wrap(label.to_string(), rg(14.0), t.ink);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(18.0 + 9.0 + g.size().x, 26.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let hov = resp.hovered() && ui.is_enabled();
    let b = Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), vec2(18.0, 18.0));
    let p = ui.painter();
    if *on {
        p.rect_filled(b, 5.0, if hov { t.accent_hover } else { t.accent });
        let pt = |x: f32, y: f32| pos2(b.left() + b.width() * x, b.top() + b.height() * y);
        p.add(epaint::PathShape::line(vec![pt(0.26, 0.52), pt(0.43, 0.68), pt(0.75, 0.34)], Stroke::new(2.0, t.on_accent)));
    } else {
        p.rect(b, 5.0, ui.visuals().text_edit_bg_color(), Stroke::new(1.0, if hov { t.ink3 } else { t.line_strong }), StrokeKind::Inside);
    }
    p.galley(pos2(b.right() + 9.0, rect.center().y - g.size().y / 2.0), g, t.ink);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A row of mutually exclusive choices drawn as one pill (replaces radio buttons).
pub(crate) fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let t = th();
    let font = md(13.5);
    let gs: Vec<_> = options.iter().map(|(_, l)| ui.painter().layout_no_wrap(l.to_string(), font.clone(), Color32::PLACEHOLDER)).collect();
    let ws: Vec<f32> = gs.iter().map(|g| g.size().x + 26.0).collect();
    let (outer, _) = ui.allocate_exact_size(vec2(ws.iter().sum::<f32>() + 6.0, ROW_H), Sense::hover());
    ui.painter().rect_filled(outer, 9.0, t.chip);
    let mut x = outer.left() + 3.0;
    let mut changed = false;
    for (k, ((v, _), g)) in options.iter().zip(gs).enumerate() {
        let r = Rect::from_min_size(pos2(x, outer.top() + 3.0), vec2(ws[k], ROW_H - 6.0));
        x += ws[k];
        let resp = ui.interact(r, ui.id().with(("seg", k, outer.left() as i32, outer.top() as i32)), Sense::click());
        let sel = *value == *v;
        if resp.clicked() && !sel {
            *value = *v;
            changed = true;
        }
        if sel {
            ui.painter().rect(r, 7.0, if t.dark { t.line_strong } else { t.surface }, Stroke::new(1.0, if t.dark { Color32::TRANSPARENT } else { t.line }), StrokeKind::Inside);
        }
        let c = if sel || resp.hovered() { t.ink } else { t.ink2 };
        ui.painter().galley(r.center() - g.size() / 2.0, g, c);
    }
    changed
}

/// Tabs along the top of a dialog body, underlined, with a line across the full width.
fn tabs(ui: &mut Ui, cur: &mut usize, items: &[(usize, &str)]) {
    let t = th();
    let w = ui.max_rect().width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
    ui.painter().hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, t.line));
    let mut x = row.left() + PAD;
    for (k, label) in items {
        let sel = *cur == *k;
        let g = ui.painter().layout_no_wrap(label.to_string(), md(14.0), Color32::PLACEHOLDER);
        let r = Rect::from_min_size(pos2(x, row.top()), vec2(g.size().x + 4.0, row.height()));
        let resp = ui.interact(r.expand2(vec2(8.0, 0.0)), ui.id().with(("tab", k)), Sense::click());
        if resp.clicked() {
            *cur = *k;
        }
        let c = if sel || resp.hovered() { t.ink } else { t.ink2 };
        ui.painter().galley(pos2(r.left() + 2.0, r.center().y - g.size().y / 2.0 - 2.0), g, c);
        if sel {
            ui.painter().rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - 2.5), pos2(r.right(), r.bottom())), 1.5, t.accent);
        }
        x = r.right() + 22.0;
    }
    ui.add_space(16.0);
}

/// A date text box with a calendar button that opens a picker.
pub(crate) fn date_field(ui: &mut Ui, text: &mut String, id: &str, today: chrono::NaiveDate) {
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.add(input(text).desired_width(170.0).hint_text("no date"));
    let t = th();
    let (rect, resp) = ui.allocate_exact_size(vec2(ROW_H, ROW_H), Sense::click());
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&resp));
    let hov = resp.hovered() && ui.is_enabled();
    ui.painter().rect(rect, 7.0, if open { t.accent_soft } else if hov { t.hover } else { t.surface }, Stroke::new(1.0, if open { t.accent } else { t.line_strong }), StrokeKind::Inside);
    icon(ui.painter(), Icon::Calendar, rect.center(), 15.0, if open { t.accent_ink } else { t.ink2 });
    let resp = resp.on_hover_text("Pick the day on a calendar");
    Popup::menu(&resp).show(|ui| {
        let cur = crate::model::parse_date(text).or_else(|| crate::model::parse_datetime(text).map(|x| x.0));
        if let Some(d) = crate::easy::date_picker_ui(ui, Id::new(("dlg_date", id)), cur, today, None) {
            *text = crate::model::fmt_date_short(d);
            ui.close();
        }
    });
}

/// A tinted box for read-only notes inside a dialog.
pub(crate) fn note_box(ui: &mut Ui, ic: Icon, title: &str, lines: &[String]) {
    let t = th();
    Frame::NONE.fill(t.sunken).stroke(Stroke::new(1.0, t.line)).corner_radius(10.0).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icon(ui.painter(), ic, r.center(), 15.0, t.accent);
            ui.label(RichText::new(title).font(sb(13.5)).color(t.ink));
        });
        Frame::NONE.inner_margin(Margin { left: 24, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for line in lines {
                ui.label(RichText::new(line).font(rg(13.5)).color(t.ink2));
            }
        });
    });
}

/// A small read-only figure: a grey caption over a value.
pub(crate) fn stat(ui: &mut Ui, w: f32, caption: &str, value: &str) {
    let t = th();
    Frame::NONE.fill(t.sunken).stroke(Stroke::new(1.0, t.line)).corner_radius(10.0).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(w - 26.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(RichText::new(caption).font(md(12.0)).color(t.ink3));
            ui.add(Label::new(RichText::new(value).font(sb(15.0)).color(t.ink)).truncate());
        });
    });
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
    ("⌘C / ⌘X / ⌘V", "Copy / cut / paste tasks"),
    ("⌘D", "Duplicate the selected tasks"),
    ("⌘A", "Select all tasks"),
    ("Esc", "Clear the selection"),
    ("⌃⇧F5", "Scroll to the selected task"),
    ("⌘Z / ⇧⌘Z", "Undo / redo"),
    ("⌘+ / ⌘−", "Zoom the timescale"),
    ("⌘S / ⇧⌘S", "Save / save as"),
    ("⌘N / ⌘O", "New / open"),
    ("F1", "This help"),
];

impl PlanApp {
    pub fn show_dialogs(&mut self, ctx: &Context) {
        let Some(mut d) = self.dialog.take() else { return };
        let mut keep = true;
        if matches!(d, Dialog::Forecast(_) | Dialog::History(_) | Dialog::Compare(_) | Dialog::Merge(_) | Dialog::Report(_) | Dialog::Rescue(_)) {
            keep = self.show_power_dialog(ctx, &mut d);
        }
        match &mut d {
            Dialog::Forecast(_) | Dialog::History(_) | Dialog::Compare(_) | Dialog::Merge(_) | Dialog::Report(_) | Dialog::Rescue(_) => {}
            Dialog::Message { title: t, text } => {
                let r = dialog(ctx, "msg", 440.0, t, None, |ui| {
                    body(ui, |ui| para(ui, text));
                    footer(ui, |ui| btn(ui, "OK", Btn::Primary).clicked())
                });
                if r.inner || r.closed {
                    keep = false;
                }
            }
            Dialog::ShareLink { link, copied } => {
                let long = link.len() > crate::share::LONG_LINK;
                let r = dialog(ctx, "share", 520.0, "Share a link", Some("Anyone who opens it sees a copy of this plan in their browser, with nothing to install."), |ui| {
                    body(ui, |ui| {
                        let mut shown = link.as_str();
                        let w = ui.available_width();
                        let field = ui.add(TextEdit::singleline(&mut shown).font(rg(13.0)).margin(Margin::symmetric(10, 0)).min_size(vec2(w, ROW_H)).vertical_align(Align::Center));
                        // clicking the link selects it, for copying by hand
                        if field.gained_focus() {
                            if let Some(mut st) = TextEdit::load_state(ui.ctx(), field.id) {
                                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(link.chars().count()))));
                                st.store(ui.ctx(), field.id);
                            }
                        }
                        ui.add_space(12.0);
                        let mut lines = vec![
                            "The plan travels inside the link itself: nothing is uploaded or kept online.".to_string(),
                            "Anyone with the link can see everything in the plan, including notes and people.".to_string(),
                            "It's a snapshot: changes made after now need a new link.".to_string(),
                        ];
                        if long {
                            lines.push(format!("This link is long ({} characters). Some chat and email apps cut long links off; if it doesn't open, send the .plandeck file instead.", link.len()));
                        }
                        note_box(ui, if long { Icon::Alert } else { Icon::Info }, "How the link works", &lines);
                    });
                    footer(ui, |ui| {
                        if btn(ui, if *copied { "Copied" } else { "Copy link" }, Btn::Primary).clicked() {
                            ui.ctx().copy_text(link.clone());
                            *copied = true;
                        }
                        btn(ui, "Close", Btn::Secondary).clicked()
                    })
                });
                if *copied && !self.status.starts_with("Link copied") {
                    self.status = "Link copied – paste it into a message or email".into();
                }
                if r.inner || r.closed {
                    keep = false;
                }
            }
            Dialog::GetDesktop => {
                let os = crate::storage::desktop_os();
                let r = dialog(ctx, "desktop", 520.0, "Get PlanDeck for your desktop", Some("You're using PlanDeck in the browser. The desktop app is the same planner, with a few things a web page can't do."), |ui| {
                    body(ui, |ui| {
                        let t = th();
                        ui.spacing_mut().item_spacing.y = 12.0;
                        for (ic, title, text) in [
                            (Icon::Save, "Saves right into your files", "Save writes the .mpp or .plandeck file you opened, instead of downloading a new copy each time."),
                            (Icon::Clock, "Auto save and a time machine", "Changes are saved as you work, and earlier versions of a plan are kept to go back to."),
                            (Icon::Chat, "The Assistant", "Ask Claude to build or change your plan in plain words."),
                            (Icon::Folder, "Its own window, offline", "Opens from your Dock, Start menu or a double-click on a project file, with or without the internet."),
                        ] {
                            ui.horizontal_top(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 17.0, t.accent_soft);
                                icon(ui.painter(), ic, r.center(), 16.0, t.accent);
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(RichText::new(title).font(sb(14.0)).color(t.ink));
                                    ui.add(Label::new(RichText::new(text).font(rg(13.5)).color(t.ink2)).wrap());
                                });
                            });
                        }
                        hint(ui, "You can come back to this any time from Help (the ? button).");
                    });
                    footer(ui, |ui| {
                        let label = os.map_or("Download PlanDeck".to_string(), |os| format!("Download for {os}"));
                        if btn(ui, &label, Btn::Primary).clicked() {
                            crate::update::open_page(crate::update::RELEASES_PAGE);
                            return true;
                        }
                        btn(ui, "Keep using the browser", Btn::Secondary).clicked()
                    })
                });
                if r.inner || r.closed {
                    keep = false;
                }
            }
            Dialog::About => {
                let r = dialog(ctx, "about", 560.0, "PlanDeck", Some("Plan tasks, link them, assign people and follow progress on a Gantt chart."), |ui| {
                    body(ui, |ui| {
                        ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 260.0).clamp(200.0, 520.0)).auto_shrink([false, true]).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            let bullet = |ui: &mut Ui, s: &str| {
                                ui.horizontal_top(|ui| {
                                    ui.label(RichText::new("•").font(rg(14.0)).color(th().ink3));
                                    ui.add(Label::new(RichText::new(s).font(rg(14.0)).color(th().ink2)).wrap());
                                });
                            };
                            ui.label(RichText::new(format!("Version {}", crate::update::CURRENT)).font(rg(13.0)).color(th().ink3));
                            ui.add_space(4.0);
                            ui.label(RichText::new("Files").font(sb(14.0)).color(th().ink));
                            bullet(ui, "Opens Microsoft Project .mpp files (Project 2000 to current), .mpt templates, .mpx files, Project XML files and CSV or TSV task lists from a spreadsheet.");
                            bullet(ui, "Reads tasks, outline, dates, durations, % complete, links, resources, assignments, notes, custom fields, calendars (work weeks and exceptions), constraints, deadlines, actual dates and assignment units and work.");
                            bullet(ui, "Saves as .mpp (Project 2010 format), .mpt, .mpx, Project XML or .plandeck, and exports CSV and iCalendar (.ics) files.");
                            section(ui, "Getting around", None);
                            bullet(ui, &crate::modern::keys("Press ⌘K to find any command or task by typing; ⌘F searches the task list."));
                            bullet(ui, "Select a row and just start typing to rename it; Enter edits, Tab moves to the next cell.");
                            bullet(ui, "Click the circle in front of a task to mark it complete. Right-click a task for more.");
                            bullet(ui, "In the Grid, Filter, Sort and Group narrow and rearrange the list; save the combination as a view to come back to it.");
                            bullet(ui, "Type a whole sentence as a new task: \"Bake cake 2 days after Buy flour @Sam\".");
                            bullet(ui, "Simple mode (in the sidebar) shows just the basics in everyday words; turn it off for every Microsoft Project tool.");
                            section(ui, "Keyboard shortcuts", None);
                            let t = th();
                            for (k, v) in SHORTCUTS {
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(vec2(160.0, 24.0), Sense::hover());
                                    let g = ui.painter().layout_no_wrap(crate::modern::keys(k), md(12.0), t.ink);
                                    let chip = Rect::from_min_size(pos2(r.left(), r.center().y - 11.0), vec2(g.size().x + 14.0, 22.0));
                                    ui.painter().rect(chip, 6.0, t.chip, Stroke::new(1.0, t.line), StrokeKind::Inside);
                                    ui.painter().galley(chip.center() - g.size() / 2.0, g, t.ink);
                                    ui.label(RichText::new(*v).font(rg(13.5)).color(t.ink2));
                                });
                            }
                        });
                    });
                    footer(ui, |ui| {
                        let close = btn(ui, "Close", Btn::Primary).clicked();
                        if btn(ui, "Show the tips again", Btn::Secondary).clicked() {
                            self.actions.push(Action::ShowTips);
                            return true;
                        }
                        if ON_WEB && btn(ui, "Get the desktop app", Btn::Ghost).clicked() {
                            self.actions.push(Action::GetDesktop);
                            return true;
                        }
                        close
                    })
                });
                if r.inner || r.closed {
                    keep = false;
                }
            }
            Dialog::SaveView { name, error } => {
                let mut save = false;
                let r = dialog(ctx, "saveview", 480.0, "Save view", Some("Keep this filter, sort and grouping so you can come back to it."), |ui| {
                    body(ui, |ui| {
                        field(ui, "Name", |ui| {
                            let resp = ui.add(input(name).desired_width(300.0));
                            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                save = true;
                            }
                        });
                        if !error.is_empty() {
                            para(ui, error);
                        }
                    });
                    footer(ui, |ui| {
                        if btn(ui, "Save view", Btn::Primary).clicked() {
                            save = true;
                        }
                        btn(ui, "Cancel", Btn::Secondary).clicked()
                    })
                });
                if save {
                    if name.trim().is_empty() {
                        *error = "Give the view a name.".into();
                    } else {
                        self.save_grid_view(name);
                        keep = false;
                    }
                } else if r.inner || r.closed {
                    keep = false;
                }
            }
            Dialog::SaveAs { name, ext, then } => {
                let mut go = false;
                let r = dialog(ctx, "saveas", 520.0, "Save as", Some("The project downloads to your computer."), |ui| {
                    body(ui, |ui| {
                        field(ui, "File name", |ui| {
                            let r = ui.add(input(name).desired_width(300.0));
                            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                go = true;
                            }
                        });
                        field(ui, "Format", |ui| {
                            let cur = crate::app::SAVE_FORMATS.iter().find(|f| f.1 == *ext).map(|f| f.0).unwrap_or_default();
                            ComboBox::from_id_salt("saveasfmt").selected_text(cur).width(300.0).show_ui(ui, |ui| {
                                for (label, e) in crate::app::SAVE_FORMATS {
                                    ui.selectable_value(ext, e, label);
                                }
                            });
                        });
                    });
                    footer(ui, |ui| {
                        if btn(ui, "Download", Btn::Primary).clicked() {
                            go = true;
                        }
                        btn(ui, "Cancel", Btn::Secondary).clicked()
                    })
                });
                let stem = name.trim().trim_end_matches(&format!(".{ext}")).to_string();
                if go && !stem.is_empty() {
                    keep = false;
                    let path = std::path::PathBuf::from("/opened").join(format!("{stem}.{ext}"));
                    if self.save_to(path) {
                        if let Some(a) = then.take() {
                            self.run_unguarded(a);
                        }
                    }
                } else if r.inner || r.closed {
                    keep = false;
                }
            }
            Dialog::ConfirmDiscard { then, why } => {
                let name = self.display_name();
                let why = why.clone();
                let mut choice = 0;
                let r = dialog(ctx, "confirm", 440.0, "Save changes?", None, |ui| {
                    body(ui, |ui| {
                        if let Some(why) = &why {
                            para(ui, why);
                        }
                        para(ui, &format!("Do you want to save the changes you made to “{name}”? Your changes will be lost if you don't save them."))
                    });
                    footer(ui, |ui| {
                        if btn(ui, "Save", Btn::Primary).clicked() {
                            choice = 1;
                        }
                        if btn(ui, "Cancel", Btn::Secondary).clicked() {
                            choice = 3;
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            if btn(ui, "Don't save", Btn::Secondary).clicked() {
                                choice = 2;
                            }
                        });
                    });
                });
                if r.closed && choice == 0 {
                    choice = 3;
                }
                let then = then.clone();
                match choice {
                    1 => {
                        keep = false;
                        if self.save() {
                            self.dirty = false;
                            self.run_unguarded(then);
                        } else if let Some(Dialog::SaveAs { then: after, .. }) = &mut self.dialog {
                            // in the browser an untitled plan is saved once "Save as" is answered
                            *after = Some(then);
                        }
                    }
                    2 => {
                        keep = false;
                        self.dirty = false;
                        self.clear_recovery();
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
                let days = self.proj.calendar().work_between(s, f) as f64 / self.proj.minutes_per_day.max(1) as f64;
                let bases: Vec<(u32, String)> = self.proj.calendars.iter().filter(|c| c.is_base()).map(|c| (c.uid, c.name.clone())).collect();
                let (n_tasks, n_res) = (self.proj.tasks.len(), self.proj.resources.len());
                let r = dialog(ctx, "projinfo", 560.0, "Project Information", Some("Settings and totals for the whole project."), |ui| {
                    body(ui, |ui| {
                        let wide = (ui.available_width() - LABEL_W - 8.0).min(360.0);
                        field(ui, "Name", |ui| {
                            ui.add(input(&mut st.name).desired_width(wide));
                        });
                        field(ui, "Manager", |ui| {
                            ui.add(input(&mut st.manager).desired_width(wide));
                        });
                        field(ui, "Start date", |ui| {
                            ui.add(input(&mut st.start).desired_width(170.0));
                            hint(ui, "e.g. 2026-12-07");
                        });
                        field(ui, "Status date", |ui| {
                            ui.add(input(&mut st.status_date).desired_width(170.0).hint_text("NA"));
                            hint(ui, "NA for none");
                        });
                        field(ui, "Calendar", |ui| {
                            let cur = bases.iter().find(|b| b.0 == st.calendar).map(|b| b.1.clone()).unwrap_or_default();
                            ComboBox::from_id_salt("projcal").selected_text(cur).width(220.0).show_ui(ui, |ui| {
                                for (uid, name) in &bases {
                                    ui.selectable_value(&mut st.calendar, *uid, name.as_str());
                                }
                            });
                        });
                        field(ui, "Currency", |ui| {
                            ui.add(input(&mut st.currency).desired_width(64.0));
                        });
                        section(ui, "Statistics", None);
                        let gap = 10.0;
                        let w = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
                        let figures = [
                            ("Start", fmt_date(s)),
                            ("Finish", fmt_date(f)),
                            ("Duration", format!("{} days", fmt_num((days * 10.0).round() / 10.0))),
                            ("Work", format!("{} hrs", fmt_num(work.round()))),
                            ("Cost", money(cost, &st.currency)),
                            ("Complete", format!("{:.0}%", pct)),
                        ];
                        for row in figures.chunks(3) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for (c, v) in row {
                                    stat(ui, w, c, v);
                                }
                            });
                        }
                        hint(ui, &format!("{n_tasks} tasks · {n_res} resources"));
                        error_banner(ui, &st.error);
                    });
                    footer(ui, |ui| {
                        ok = btn(ui, "OK", Btn::Primary).clicked();
                        cancel = btn(ui, "Cancel", Btn::Secondary).clicked();
                    });
                });
                if cancel || r.closed {
                    keep = false;
                } else if ok {
                    let status = st.status_date.trim();
                    let status = if status.is_empty() || status.eq_ignore_ascii_case("na") { Ok(None) } else { parse_date(status).map(Some).ok_or(()) };
                    match (parse_date(&st.start), status) {
                        (None, _) => st.error = "The start date isn't a date I can read.".into(),
                        (_, Err(())) => st.error = "The status date isn't a date I can read.".into(),
                        (Some(date), Ok(status)) => {
                            self.checkpoint();
                            self.proj.name = st.name.trim().to_string();
                            self.proj.manager = st.manager.trim().to_string();
                            self.proj.currency = st.currency.trim().to_string();
                            self.proj.calendar_uid = st.calendar;
                            self.proj.start = date;
                            self.proj.status_date = status;
                            self.changed();
                            keep = false;
                        }
                    }
                }
            }
            Dialog::WorkingTime(st) => {
                let mut ok = false;
                let mut cancel = false;
                let owners: HashMap<u32, String> = self.proj.resources.iter().filter_map(|r| Some((r.calendar?, r.name.clone()))).collect();
                let r = dialog(ctx, "worktime", 680.0, "Change Working Time", Some("Set the hours people work, and the days off."), |ui| {
                    body(ui, |ui| {
                        let max_h = (ui.ctx().content_rect().height() - 250.0).clamp(240.0, 620.0);
                        ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).id_salt("wtscroll").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    let label_of = |c: &WorkCalendar| {
                        let mut s = c.name.clone();
                        if let Some(o) = owners.get(&c.uid) {
                            if *o != c.name {
                                s = format!("{s} ({o})");
                            }
                        }
                        if c.uid == st.project_cal {
                            s.push_str(" (Project Calendar)");
                        }
                        s
                    };
                    let mut switch_to = None;
                    field(ui, "For calendar", |ui| {
                        let cur = st.cals.iter().find(|c| c.uid == st.cur).map(&label_of).unwrap_or_default();
                        ComboBox::from_id_salt("wtcal").selected_text(cur).width(320.0).show_ui(ui, |ui| {
                            for c in &st.cals {
                                if ui.selectable_label(c.uid == st.cur, label_of(c)).clicked() {
                                    switch_to = Some(c.uid);
                                }
                            }
                        });
                    });
                    let bases: Vec<(u32, String)> = st.cals.iter().filter(|c| c.is_base() && c.uid != st.cur).map(|c| (c.uid, c.name.clone())).collect();
                    let is_resource_cal = owners.contains_key(&st.cur);
                    field(ui, "Base calendar", |ui| {
                        let cur = st.base.and_then(|b| bases.iter().find(|x| x.0 == b)).map(|x| x.1.clone()).unwrap_or_else(|| "(none – a base calendar)".into());
                        ComboBox::from_id_salt("wtbase").selected_text(cur).width(320.0).show_ui(ui, |ui| {
                            if !is_resource_cal {
                                ui.selectable_value(&mut st.base, None, "(none – a base calendar)");
                            }
                            for (uid, name) in &bases {
                                ui.selectable_value(&mut st.base, Some(*uid), name.as_str());
                            }
                        });
                    });
                    field(ui, "New calendar", |ui| {
                        ui.add(input(&mut st.new_name).hint_text("Name").desired_width(170.0));
                        check(ui, &mut st.new_copy, "Copy of this one");
                        if btn(ui, "Create", Btn::Secondary).clicked() {
                            let name = st.new_name.trim().to_string();
                            if name.is_empty() {
                                st.error = "Type a name for the new calendar.".into();
                            } else if st.cals.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
                                st.error = "There is already a calendar with that name.".into();
                            } else {
                                match st.store() {
                                    Err(e) => st.error = e,
                                    Ok(()) => {
                                        let uid = st.cals.iter().map(|c| c.uid).max().unwrap_or(0) + 1;
                                        let mut c = if st.new_copy { st.cals.iter().find(|c| c.uid == st.cur).cloned().unwrap_or_else(|| WorkCalendar::standard(uid)) } else { WorkCalendar::standard(uid) };
                                        c.uid = uid;
                                        c.name = name;
                                        if st.new_copy && c.base.is_some() {
                                            // A copy of a resource calendar is a base calendar with the same times.
                                            let resolved = Cal::resolve(&st.cals, st.cur);
                                            let sunday = NaiveDate::from_ymd_opt(2001, 1, 7).unwrap();
                                            for d in 0..7 {
                                                c.week[d] = Some(resolved.periods(sunday + chrono::Duration::days(d as i64)).clone());
                                            }
                                            c.base = None;
                                        }
                                        st.cals.push(c);
                                        st.new_name.clear();
                                        st.error.clear();
                                        switch_to = Some(uid);
                                    }
                                }
                            }
                        }
                    });
                    section(ui, "Work week", Some("Working times are ranges separated by commas, e.g. 08:00-12:00, 13:00-17:00."));
                    let can_inherit = st.base.is_some();
                    Grid::new("week").num_columns(3).spacing([10.0, 8.0]).min_row_height(ROW_H).show(ui, |ui| {
                        for d in [1usize, 2, 3, 4, 5, 6, 0] {
                            ui.allocate_ui_with_layout(vec2(LABEL_W - 2.0, ROW_H), Layout::left_to_right(Align::Center), |ui| {
                                ui.set_min_width(LABEL_W - 2.0);
                                ui.label(RichText::new(DAY_NAMES[d]).font(md(13.5)).color(th().ink2));
                            });
                            let modes: &[(u8, &str)] = if can_inherit { &[(0, "Use base calendar"), (1, "Nonworking"), (2, "Working times")] } else { &[(1, "Nonworking"), (2, "Working times")] };
                            if !can_inherit && st.week_mode[d] == 0 {
                                st.week_mode[d] = 2;
                            }
                            let cur = modes.iter().find(|m| m.0 == st.week_mode[d]).map(|m| m.1).unwrap_or("");
                            ComboBox::from_id_salt(("wkmode", d)).selected_text(cur).width(170.0).show_ui(ui, |ui| {
                                for (m, l) in modes {
                                    ui.selectable_value(&mut st.week_mode[d], *m, *l);
                                }
                            });
                            let hint_text = if st.week_mode[d] == 1 { "day off" } else if st.week_mode[d] == 0 { "as base calendar" } else { "08:00-17:00" };
                            if st.week_mode[d] == 2 {
                                ui.add(input(&mut st.week_text[d]).desired_width(ui.available_width().max(200.0)).hint_text(hint_text));
                            } else {
                                let mut shown = String::new();
                                ui.add_enabled(false, input(&mut shown).desired_width(ui.available_width().max(200.0)).hint_text(hint_text));
                            }
                            ui.end_row();
                        }
                    });
                    section(ui, "Exceptions", Some("Days that differ from the work week, such as holidays. Leave the working times empty for a day off."));
                    if st.rows.is_empty() {
                        hint(ui, "No exceptions yet.");
                    } else {
                        let cw = ((ui.available_width() - 28.0 - 4.0 * 8.0) / 4.0).floor();
                        Grid::new("exgrid").num_columns(5).spacing([8.0, 8.0]).show(ui, |ui| {
                            col_head(ui, "Name");
                            col_head(ui, "Start");
                            col_head(ui, "Finish");
                            col_head(ui, "Working times");
                            ui.label("");
                            ui.end_row();
                            let mut remove = None;
                            for (k, row) in st.rows.iter_mut().enumerate() {
                                ui.add(cell(&mut row.name, cw).hint_text("Holiday"));
                                ui.add(cell(&mut row.from, cw));
                                ui.add(cell(&mut row.to, cw));
                                ui.add(cell(&mut row.times, cw).hint_text("nonworking"));
                                if icon_btn(ui, Icon::Trash, "Delete this exception").clicked() {
                                    remove = Some(k);
                                }
                                ui.end_row();
                            }
                            if let Some(k) = remove {
                                st.rows.remove(k);
                            }
                        });
                    }
                    if btn(ui, "+  Add exception", Btn::Ghost).clicked() {
                        st.rows.push(ExRow { name: String::new(), from: String::new(), to: String::new(), times: String::new() });
                    }
                    section(ui, "Options", Some("Used to turn days and weeks into hours."));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (label, val, w) in [("Hours per day", &mut st.hours_day, 64.0), ("Hours per week", &mut st.hours_week, 64.0), ("Days per month", &mut st.days_month, 64.0)] {
                            ui.label(RichText::new(label).font(md(13.5)).color(th().ink2));
                            ui.add(input(val).desired_width(w));
                            ui.add_space(12.0);
                        }
                    });
                    if let Some(uid) = switch_to {
                        if uid != st.cur {
                            match st.store() {
                                Ok(()) => {
                                    st.load(uid);
                                    st.error.clear();
                                }
                                Err(e) => st.error = e,
                            }
                        }
                    }
                        });
                        error_banner(ui, &st.error);
                    });
                    footer(ui, |ui| {
                        ok = btn(ui, "OK", Btn::Primary).clicked();
                        cancel = btn(ui, "Cancel", Btn::Secondary).clicked();
                    });
                });
                if cancel || r.closed {
                    keep = false;
                } else if ok {
                    let num = |s: &str| s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| *v > 0.0);
                    let opts = (num(&st.hours_day), num(&st.hours_week), num(&st.days_month));
                    match (st.store(), opts) {
                        (Err(e), _) => st.error = e,
                        (Ok(()), (Some(hd), Some(hw), Some(dm))) if hd <= 24.0 && hw <= 168.0 => {
                            self.checkpoint();
                            self.proj.calendars = st.cals.clone();
                            // a tiny value must not round to 0, which later code divides by
                            self.proj.minutes_per_day = ((hd * 60.0).round() as i64).max(1);
                            self.proj.minutes_per_week = ((hw * 60.0).round() as i64).max(1);
                            self.proj.days_per_month = (dm.round() as i64).max(1);
                            self.changed();
                            keep = false;
                        }
                        _ => st.error = "Hours per day, hours per week and days per month must be positive numbers.".into(),
                    }
                }
            }
            Dialog::TaskInfo(st) => {
                let mut ok = false;
                let mut cancel = false;
                let n = self.proj.tasks.len();
                let ids: Vec<(usize, String)> = (0..n).filter(|&i| i != st.idx).map(|i| (i + 1, self.proj.tasks[i].name.clone())).collect();
                let res_list: Vec<(u32, String, ResKind)> = self.proj.resources.iter().map(|r| (r.uid, r.name.clone(), r.kind)).collect();
                let bases: Vec<(u32, String)> = self.proj.calendars.iter().filter(|c| c.is_base()).map(|c| (c.uid, c.name.clone())).collect();
                let simple = self.simple();
                let today = self.today;
                let why = self.proj.index_of_uid(st.uid).map(|i| self.why_dates(i)).unwrap_or_default();
                if simple && st.tab == 3 {
                    st.tab = 0;
                }
                let heading = if simple { "Task details" } else { "Task Information" };
                let sub = format!("Task {} · ID {}", st.idx + 1, st.uid);
                let r = dialog(ctx, "taskinfo", 660.0, heading, Some(&sub), |ui| {
                    let items: Vec<(usize, &str)> = if simple {
                        vec![(0, "General"), (1, "Comes after"), (2, "Who"), (4, "Notes")]
                    } else {
                        vec![(0, "General"), (1, "Predecessors"), (2, "Resources"), (3, "Advanced"), (4, "Notes")]
                    };
                    tabs(ui, &mut st.tab, &items);
                    body(ui, |ui| {
                    let full = ui.available_width();
                    field(ui, "Name", |ui| {
                        ui.add(input(&mut st.name).desired_width(full - LABEL_W - 8.0));
                    });
                    let min_h = (ui.ctx().content_rect().height() - 330.0).clamp(220.0, 360.0);
                    ScrollArea::vertical().max_height(min_h).min_scrolled_height(min_h).auto_shrink([false, false]).id_salt(("tiscroll", st.tab)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        ui.set_width(full - 4.0);
                        match st.tab {
                            0 => {
                                if st.summary {
                                    note_box(ui, Icon::Info, "Summary task", &["Its dates and duration come from its subtasks.".to_string()]);
                                }
                                ui.add_enabled_ui(!st.summary, |ui| {
                                    field(ui, "Duration", |ui| {
                                        ui.add(input(&mut st.dur).desired_width(120.0));
                                        hint(ui, "e.g. 3d, 2w, 4h");
                                    });
                                    field(ui, "Start", |ui| date_field(ui, &mut st.start, "start", today));
                                    field(ui, "Finish", |ui| date_field(ui, &mut st.finish, "finish", today));
                                    field(ui, if simple { "Done" } else { "% Complete" }, |ui| {
                                        ui.spacing_mut().slider_width = 200.0;
                                        ui.add(Slider::new(&mut st.pct, 0..=100).suffix("%").trailing_fill(true));
                                    });
                                    if simple {
                                        field(ui, "Must be done by", |ui| {
                                            if st.deadline.trim().eq_ignore_ascii_case("na") {
                                                st.deadline.clear();
                                            }
                                            date_field(ui, &mut st.deadline, "deadline", today);
                                            hint(ui, "optional");
                                        });
                                    }
                                });
                                if !simple {
                                    ui.add_enabled_ui(!st.summary, |ui| {
                                        field(ui, "Actual start", |ui| {
                                            ui.add(input(&mut st.actual_start).desired_width(210.0).hint_text("NA"));
                                        });
                                        field(ui, "Actual finish", |ui| {
                                            ui.add(input(&mut st.actual_finish).desired_width(210.0).hint_text("NA"));
                                        });
                                        field(ui, "Priority", |ui| {
                                            ui.add(input(&mut st.priority).desired_width(72.0));
                                            hint(ui, "0–1000");
                                        });
                                        field(ui, "Schedule mode", |ui| {
                                            segmented(ui, &mut st.manual, &[(false, "Auto scheduled"), (true, "Manually scheduled")]);
                                        });
                                    });
                                }
                                ui.add_enabled_ui(!st.summary, |ui| {
                                    field(ui, "", |ui| {
                                        check(ui, &mut st.milestone, if simple { "It's a milestone (a moment, no length)" } else { "Mark task as milestone" });
                                    });
                                });
                                if !why.is_empty() {
                                    ui.add_space(2.0);
                                    note_box(ui, Icon::Info, "Why these dates?", &why);
                                }
                            }
                            1 => {
                                para(ui, "Tasks that must happen before this one.");
                                if !st.preds.is_empty() {
                                    let name_w = (ui.available_width() - 64.0 - 190.0 - 80.0 - 28.0 - 4.0 * 10.0 - 12.0).max(120.0);
                                    Grid::new("preds").num_columns(5).spacing([10.0, 8.0]).show(ui, |ui| {
                                        col_head(ui, "ID");
                                        col_head(ui, "Task name");
                                        col_head(ui, "Type");
                                        col_head(ui, "Lag");
                                        ui.label("");
                                        ui.end_row();
                                        let mut remove = None;
                                        for (k, row) in st.preds.iter_mut().enumerate() {
                                            ui.add(cell(&mut row.id, 64.0));
                                            let name = row.id.trim().parse::<usize>().ok().and_then(|id| ids.iter().find(|x| x.0 == id)).map(|x| x.1.clone()).unwrap_or_else(|| "—".into());
                                            ui.allocate_ui_with_layout(vec2(name_w, ROW_H), Layout::left_to_right(Align::Center), |ui| {
                                                ui.set_min_width(name_w);
                                                ui.add(Label::new(RichText::new(name).font(rg(14.0)).color(th().ink)).truncate());
                                            });
                                            ComboBox::from_id_salt(("ptype", k)).selected_text(row.kind.long_label()).width(190.0).show_ui(ui, |ui| {
                                                for lt in LinkType::ALL {
                                                    ui.selectable_value(&mut row.kind, lt, lt.long_label());
                                                }
                                            });
                                            ui.add(cell(&mut row.lag, 80.0).hint_text("0d"));
                                            if icon_btn(ui, Icon::Trash, "Remove this link").clicked() {
                                                remove = Some(k);
                                            }
                                            ui.end_row();
                                        }
                                        if let Some(k) = remove {
                                            st.preds.remove(k);
                                        }
                                    });
                                }
                                ui.horizontal(|ui| {
                                    ComboBox::from_id_salt("addpred").selected_text(RichText::new("+  Add a task this depends on…").color(th().ink2)).width(320.0).show_ui(ui, |ui| {
                                        for (id, name) in &ids {
                                            if ui.selectable_label(false, format!("{id}  {name}")).clicked() {
                                                st.preds.push(PredRow { id: id.to_string(), kind: LinkType::FS, lag: String::new() });
                                            }
                                        }
                                    });
                                });
                            }
                            2 => {
                                if res_list.is_empty() {
                                    note_box(ui, Icon::People, "No resources yet", &["Add them in the Resource Sheet, or type names in the Resource Names column.".to_string()]);
                                }
                                if !st.asg.is_empty() {
                                    let name_w = (ui.available_width() - 100.0 - 120.0 - 28.0 - 3.0 * 10.0 - 12.0).max(140.0);
                                    Grid::new("asg").num_columns(4).spacing([10.0, 8.0]).show(ui, |ui| {
                                        col_head(ui, "Resource name");
                                        col_head(ui, "Units");
                                        col_head(ui, "Work");
                                        ui.label("");
                                        ui.end_row();
                                        let mut remove = None;
                                        for (k, row) in st.asg.iter_mut().enumerate() {
                                            let (name, kind) = res_list.iter().find(|r| r.0 == row.res).map(|r| (r.1.clone(), r.2)).unwrap_or((String::new(), ResKind::Work));
                                            ui.allocate_ui_with_layout(vec2(name_w, ROW_H), Layout::left_to_right(Align::Center), |ui| {
                                                ui.set_min_width(name_w);
                                                ui.add(Label::new(RichText::new(name).font(rg(14.0)).color(th().ink)).truncate());
                                            });
                                            ui.add(cell(&mut row.units, 100.0));
                                            if kind == ResKind::Work {
                                                ui.add(cell(&mut row.work, 120.0));
                                            } else {
                                                ui.label("");
                                            }
                                            if icon_btn(ui, Icon::Trash, "Remove").clicked() {
                                                remove = Some(k);
                                            }
                                            ui.end_row();
                                        }
                                        if let Some(k) = remove {
                                            st.asg.remove(k);
                                        }
                                    });
                                }
                                if !res_list.is_empty() {
                                    ComboBox::from_id_salt("addres").selected_text(RichText::new(if simple { "+  Add a person…" } else { "+  Add a resource…" }).color(th().ink2)).width(320.0).show_ui(ui, |ui| {
                                        for (uid, name, kind) in &res_list {
                                            if st.asg.iter().any(|a| a.res == *uid) {
                                                continue;
                                            }
                                            if ui.selectable_label(false, name.as_str()).clicked() {
                                                let units = if *kind == ResKind::Material { "1".to_string() } else { "100%".to_string() };
                                                st.asg.push(AsgRow { res: *uid, units, work: String::new(), orig_work: String::new() });
                                            }
                                        }
                                    });
                                }
                            }
                            3 => {
                                field(ui, "Constraint type", |ui| {
                                    ComboBox::from_id_salt("ctype").selected_text(st.ctype.label()).width(220.0).show_ui(ui, |ui| {
                                        for c in ConstraintType::ALL {
                                            ui.selectable_value(&mut st.ctype, c, c.label());
                                        }
                                    });
                                });
                                field(ui, "Constraint date", |ui| {
                                    ui.add_enabled_ui(st.ctype.needs_date(), |ui| date_field(ui, &mut st.cdate, "cdate", today));
                                });
                                field(ui, "Deadline", |ui| date_field(ui, &mut st.deadline, "deadline", today));
                                ui.add_enabled_ui(!st.summary, |ui| {
                                    field(ui, "Calendar", |ui| {
                                        let cur = st.calendar.and_then(|c| bases.iter().find(|b| b.0 == c)).map(|b| b.1.clone()).unwrap_or_else(|| "None".into());
                                        ComboBox::from_id_salt("tcal").selected_text(cur).width(220.0).show_ui(ui, |ui| {
                                            ui.selectable_value(&mut st.calendar, None, "None");
                                            for (uid, name) in &bases {
                                                ui.selectable_value(&mut st.calendar, Some(*uid), name.as_str());
                                            }
                                        });
                                    });
                                    field(ui, "", |ui| {
                                        ui.add_enabled_ui(st.calendar.is_some(), |ui| check(ui, &mut st.ignore_res_cal, "Scheduling ignores resource calendars"));
                                    });
                                    field(ui, "Task type", |ui| {
                                        ComboBox::from_id_salt("ttype").selected_text(st.task_type.label()).width(220.0).show_ui(ui, |ui| {
                                            for k in TaskType::ALL {
                                                ui.selectable_value(&mut st.task_type, k, k.label());
                                            }
                                        });
                                    });
                                    field(ui, "", |ui| {
                                        ui.add_enabled_ui(st.task_type != TaskType::FixedWork, |ui| check(ui, &mut st.effort_driven, "Effort driven"));
                                    });
                                });
                            }
                            _ => {
                                ui.add(
                                    TextEdit::multiline(&mut st.notes)
                                        .font(rg(14.0))
                                        .margin(Margin::same(12))
                                        .desired_width(ui.available_width())
                                        .min_size(vec2(0.0, min_h - 8.0))
                                        .hint_text("Write anything about this task…"),
                                );
                            }
                        }
                    });
                    error_banner(ui, &st.error);
                    });
                    footer(ui, |ui| {
                        ok = btn(ui, "OK", Btn::Primary).clicked();
                        cancel = btn(ui, "Cancel", Btn::Secondary).clicked();
                    });
                });
                if cancel || r.closed {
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
        let mut p = self.proj.clone();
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
        let preds = p.parse_preds(i, &pred_text)?;
        let priority: u32 = st.priority.trim().parse().ok().filter(|v| *v <= 1000).ok_or("The priority must be a whole number from 0 to 1000.")?;
        {
            let t = &mut p.tasks[i];
            t.name = st.name.trim().to_string();
            t.notes = st.notes.clone();
            t.preds = preds;
            t.priority = priority;
        }

        // Advanced tab first: task type and calendar change how the rest is worked out.
        let ctype_changed = st.ctype != st.orig.6 || st.cdate.trim() != st.orig.7;
        {
            let t = &mut p.tasks[i];
            t.deadline = None;
            if !t.summary {
                t.task_type = st.task_type;
                t.effort_driven = st.task_type == TaskType::FixedWork || st.effort_driven;
                t.calendar = st.calendar;
                t.ignore_resource_calendar = st.calendar.is_some() && st.ignore_res_cal;
            }
        }
        let cal = p.task_calendar(&p.tasks[i]);
        p.tasks[i].deadline = read_dt(&st.deadline, &cal, true, "deadline")?;
        if ctype_changed {
            let date = if st.ctype.needs_date() {
                let d = read_dt(&st.cdate, &cal, st.ctype.on_finish(), "constraint date")?;
                Some(d.ok_or("This constraint type needs a date.")?)
            } else {
                None
            };
            p.set_constraint(i, st.ctype, date);
        }

        if !p.tasks[i].summary {
            // Resources.
            let mut pairs = vec![];
            for row in &st.asg {
                let material = p.res_by_uid(row.res).is_some_and(|r| r.kind == ResKind::Material);
                let t = row.units.trim().trim_end_matches('%').trim().replace(',', ".");
                let v: f64 = if t.is_empty() { if material { 1.0 } else { 100.0 } } else { t.parse().map_err(|_| format!("The units '{}' aren't a number.", row.units.trim()))? };
                let units = if material { v } else { v / 100.0 };
                if units < 0.0 {
                    return Err("Units can't be negative.".into());
                }
                pairs.push((row.res, units));
            }
            p.set_assignments(i, &pairs);
            for row in &st.asg {
                if row.work.trim() != row.orig_work.trim() && !row.work.trim().is_empty() {
                    let w = p.parse_work(&row.work).ok_or_else(|| format!("The work '{}' isn't valid (try 16h or 2d).", row.work.trim()))?;
                    if let Some(k) = p.tasks[i].assignments.iter().position(|a| a.res == row.res) {
                        p.set_assignment_work(i, k, w);
                    }
                }
            }

            // General tab.
            let mode = if st.manual { TaskMode::Manual } else { TaskMode::Auto };
            if mode == TaskMode::Manual && p.tasks[i].mode != TaskMode::Manual {
                p.tasks[i].manual_start = Some(p.tasks[i].start);
            }
            p.tasks[i].mode = mode;
            let (o_dur, o_start, o_finish, o_pct, o_as, o_af, _, _) = &st.orig;
            // a duration typed here counts too when the milestone box changes
            let new_dur = if st.dur.trim() != o_dur.trim() { Some(p.parse_dur(&st.dur).ok_or("The duration isn't valid (try 3d, 2w or 4h).")?) } else { None };
            if st.milestone != p.tasks[i].is_milestone() {
                if st.milestone {
                    // a length typed with it is kept (a milestone can have one, as in Project)
                    p.set_duration(i, new_dur.unwrap_or(0));
                    p.tasks[i].milestone = true;
                } else if p.tasks[i].duration == 0 {
                    p.set_duration(i, new_dur.filter(|&d| d > 0).unwrap_or(p.minutes_per_day));
                } else {
                    p.tasks[i].milestone = false;
                    if let Some(d) = new_dur {
                        p.set_duration(i, d);
                    }
                }
            } else if let Some(d) = new_dur {
                p.set_duration(i, d);
            }
            if st.start.trim() != o_start.trim() {
                let d = parse_date(&st.start).ok_or("The start date isn't valid.")?;
                let dt = cal.day_start(d);
                p.set_start(i, dt);
                p.tasks[i].start = dt;
            }
            if st.finish.trim() != o_finish.trim() && !st.milestone {
                let d = parse_date(&st.finish).ok_or("The finish date isn't valid.")?;
                let start = p.tasks[i].start;
                let w = cal.work_between(start, cal.day_end(d));
                if w < 0 {
                    return Err("The finish can't be before the start.".into());
                }
                p.set_duration(i, w);
            }
            if st.pct != *o_pct {
                p.schedule();
                p.set_percent(i, st.pct);
            }
            if st.actual_start.trim() != o_as.trim() {
                let v = read_dt(&st.actual_start, &cal, false, "actual start")?;
                p.set_actual_start(i, v);
                if v.is_some() && p.tasks[i].percent == 0 {
                    p.tasks[i].percent = 1.max(st.pct);
                }
            }
            if st.actual_finish.trim() != o_af.trim() {
                let v = read_dt(&st.actual_finish, &cal, true, "actual finish")?;
                if let (Some(f), Some(s)) = (v, p.tasks[i].actual_start) {
                    if f < s {
                        return Err("The actual finish can't be before the actual start.".into());
                    }
                }
                p.set_actual_finish(i, v);
            }
        }
        self.checkpoint();
        self.proj = p;
        self.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::easy::tests::{test_app, two_at_once};

    #[test]
    fn milestone_box_keeps_a_typed_duration() {
        let mut p = two_at_once();
        p.set_duration(0, 0);
        let mut app = test_app(p);
        let mpd = app.proj.minutes_per_day;
        // unticking a milestone and typing 3 days at once gives 3 days, not 1
        let mut st = TaskInfoState::from_task(&app.proj, 0);
        st.milestone = false;
        st.dur = "3d".into();
        app.apply_task_info(&st).unwrap();
        assert_eq!(app.proj.tasks[0].duration, 3 * mpd);
        assert!(!app.proj.tasks[0].is_milestone());
        // unticking alone gives a day
        app.proj.set_duration(0, 0);
        let mut st = TaskInfoState::from_task(&app.proj, 0);
        st.milestone = false;
        app.apply_task_info(&st).unwrap();
        assert_eq!(app.proj.tasks[0].duration, mpd);
    }
}
