//! Dialog windows: Task Information, Project Information, Change Working Time, messages.

use crate::{app::*, icons::{draw as icon, Icon}, model::*, modern::{display, md, rg, sb}};
use chrono::NaiveDate;
use egui::*;
use std::collections::HashMap;

pub enum Dialog {
    TaskInfo(TaskInfoState), ProjectInfo(ProjectInfoState), WorkingTime(WorkingTimeState),
    Message { title: String, text: String }, ConfirmDiscard { then: Action, why: Option<String> },
    About, GetDesktop, Forecast(crate::power::ForecastState), History(crate::power::HistoryState),
    Compare(crate::power::CompareState), Merge(crate::power::MergeState),
    Report(crate::power::ReportState), Rescue(crate::power::RescueState),
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    SaveAs { name: String, ext: &'static str, then: Option<Action> },
    SaveView { name: String, error: String }, ShareLink { link: String, copied: bool },
}

#[derive(Clone)] pub struct PredRow { pub id: String, pub kind: LinkType, pub lag: String }
#[derive(Clone)] pub struct AsgRow { pub res: u32, pub units: String, pub work: String, pub orig_work: String }
#[derive(Clone)] pub struct ExRow { pub name: String, pub from: String, pub to: String, pub times: String }

pub struct TaskInfoState {
    pub idx: usize, pub uid: u32, pub tab: usize,
    pub name: String, pub dur: String, pub start: String, pub finish: String, pub pct: u8,
    pub actual_start: String, pub actual_finish: String, pub priority: String,
    pub manual: bool, pub milestone: bool, pub summary: bool,
    pub ctype: ConstraintType, pub cdate: String, pub deadline: String,
    pub calendar: Option<u32>, pub ignore_res_cal: bool, pub task_type: TaskType, pub effort_driven: bool,
    pub preds: Vec<PredRow>, pub asg: Vec<AsgRow>, pub notes: String, pub error: String,
    orig: (String, String, String, u8, String, String, ConstraintType, String),
}
pub struct ProjectInfoState {
    pub name: String, pub manager: String, pub start: String, pub status_date: String,
    pub calendar: u32, pub currency: String, pub error: String,
}
pub struct WorkingTimeState {
    pub cals: Vec<WorkCalendar>, pub project_cal: u32, pub cur: u32,
    pub week_mode: [u8; 7], pub week_text: [String; 7], pub base: Option<u32>,
    pub rows: Vec<ExRow>, pub new_name: String, pub new_copy: bool,
    pub hours_day: String, pub hours_week: String, pub days_month: String, pub error: String,
}

const DAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
fn opt_dt(v: Option<chrono::NaiveDateTime>) -> String { v.map(fmt_datetime).unwrap_or_else(|| "NA".into()) }
fn parse_pos_f64(s: &str) -> Option<f64> { s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| *v > 0.0) }
fn fmt_per(p: &crate::calendar::Periods) -> String { crate::calendar::fmt_periods(p).replace('–', "-") }
fn sun_day(d: usize) -> NaiveDate { NaiveDate::from_ymd_opt(2001, 1, 7).unwrap() + chrono::Duration::days(d as i64) }
fn base_cals(cals: &[WorkCalendar], skip: Option<u32>) -> Vec<(u32, String)> { cals.iter().filter(|c| c.is_base() && Some(c.uid) != skip).map(|c| (c.uid, c.name.clone())).collect() }
fn units_text(p: &Project, res: u32, units: f64) -> String { if p.res_by_uid(res).is_some_and(|r| r.kind == ResKind::Material) { fmt_num(units) } else { fmt_units(units) } }
fn read_dt(s: &str, cal: &Cal, end_of_day: bool, what: &str) -> Result<Option<chrono::NaiveDateTime>, String> {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") { return Ok(None); }
    match parse_datetime(t) {
        Some((d, Some(time))) => Ok(Some(d.and_time(time))),
        Some((d, None)) => Ok(Some(if end_of_day { cal.day_end(d) } else { cal.day_start(d) })),
        None => Err(format!("The {what} isn't a date I can read (e.g. 2026-12-07 or 2026-12-07 13:00).")),
    }
}

impl TaskInfoState {
    pub fn from_task(p: &Project, i: usize) -> TaskInfoState {
        let t = &p.tasks[i];
        let (dur, start, finish) = (p.fmt_dur(t.duration), fmt_date_short(t.start.date()), fmt_date_short(t.finish.date()));
        let (cdate, a_start, a_finish) = (t.constraint.map(fmt_datetime).unwrap_or_default(), opt_dt(t.actual_start), opt_dt(t.actual_finish));
        let preds = t.preds.iter().filter_map(|l| Some(PredRow { id: (p.index_of_uid(l.pred)? + 1).to_string(), kind: l.kind, lag: p.fmt_lag(l.lag).trim_start_matches('+').into() })).collect();
        let asg = t.assignments.iter().map(|a| {
            let w = if p.res_by_uid(a.res).map_or(true, |r| r.kind == ResKind::Work) { fmt_work(a.work) } else { String::new() };
            AsgRow { res: a.res, units: units_text(p, a.res, a.units), work: w.clone(), orig_work: w }
        }).collect();
        TaskInfoState {
            idx: i, uid: t.uid, tab: 0, name: t.name.clone(), dur: dur.clone(), start: start.clone(), finish: finish.clone(),
            pct: t.percent, actual_start: a_start.clone(), actual_finish: a_finish.clone(), priority: t.priority.to_string(),
            manual: t.mode == TaskMode::Manual, milestone: t.is_milestone(), summary: t.summary, ctype: t.constraint_kind(),
            cdate: cdate.clone(), deadline: opt_dt(t.deadline), calendar: t.calendar, ignore_res_cal: t.ignore_resource_calendar,
            task_type: t.task_type, effort_driven: t.effort_driven, preds, asg, notes: t.notes.clone(), error: String::new(),
            orig: (dur, start, finish, t.percent, a_start, a_finish, t.constraint_kind(), cdate),
        }
    }
}
impl ProjectInfoState {
    pub fn from(p: &Project) -> ProjectInfoState {
        ProjectInfoState { name: p.name.clone(), manager: p.manager.clone(), start: fmt_date_short(p.start), status_date: p.status_date.map(fmt_date_short).unwrap_or_else(|| "NA".into()), calendar: p.calendar_uid, currency: p.currency.clone(), error: String::new() }
    }
}
impl WorkingTimeState {
    pub fn from(p: &Project) -> WorkingTimeState {
        let mut st = WorkingTimeState { cals: p.calendars.clone(), project_cal: p.calendar_uid, cur: p.calendar_uid, week_mode: [0; 7], week_text: Default::default(), base: None, rows: vec![], new_name: String::new(), new_copy: true, hours_day: fmt_num(p.minutes_per_day as f64 / 60.0), hours_week: fmt_num(p.minutes_per_week as f64 / 60.0), days_month: p.days_per_month.to_string(), error: String::new() };
        st.load(p.calendar_uid); st
    }
    fn load(&mut self, uid: u32) {
        let Some(c) = self.cals.iter().find(|c| c.uid == uid).cloned() else { return };
        (self.cur, self.base) = (uid, c.base);
        let resolved = Cal::resolve(&self.cals, uid);
        for d in 0..7 { (self.week_mode[d], self.week_text[d]) = match &c.week[d] { None => (0, fmt_per(resolved.periods(sun_day(d)))), Some(p) if p.is_empty() => (1, "08:00-12:00, 13:00-17:00".into()), Some(p) => (2, fmt_per(p)) }; }
        self.rows = c.exceptions.iter().map(|e| ExRow { name: e.name.clone(), from: fmt_date_short(e.from), to: fmt_date_short(e.to), times: if e.working() { fmt_per(&e.periods) } else { String::new() } }).collect();
    }
    fn store(&mut self) -> Result<(), String> {
        let mut week: [Option<Periods>; 7] = Default::default();
        for d in 0..7 {
            week[d] = match self.week_mode[d] {
                0 if self.base.is_some() => None,
                0 | 2 => {
                    let p = crate::calendar::parse_periods(&self.week_text[d]).ok_or_else(|| format!("{}: the working times can't be read. Write them like 08:00-12:00, 13:00-17:00.", DAY_NAMES[d]))?;
                    if p.is_empty() { return Err(format!("{}: enter working times, or mark the day nonworking.", DAY_NAMES[d])); }
                    Some(p)
                }
                _ => Some(vec![]),
            };
        }
        if week.iter().all(|w| w.as_ref().is_some_and(|p| p.is_empty())) { return Err("A calendar needs at least one working day.".into()); }
        let mut exceptions: Vec<CalException> = self.rows.iter().map(|r| {
            let from = parse_date(&r.from).ok_or_else(|| format!("Exception '{}': the start date can't be read.", r.name))?;
            let to = if r.to.trim().is_empty() { from } else { parse_date(&r.to).ok_or_else(|| format!("Exception '{}': the finish date can't be read.", r.name))? };
            if to < from { return Err(format!("Exception '{}' finishes before it starts.", r.name)); }
            let periods = crate::calendar::parse_periods(&r.times).ok_or_else(|| format!("Exception '{}': the working times can't be read.", r.name))?;
            Ok(CalException { name: r.name.trim().into(), from, to, periods })
        }).collect::<Result<_, String>>()?;
        exceptions.sort_by_key(|e| e.from);
        if let Some(c) = self.cals.iter_mut().find(|c| c.uid == self.cur) { (c.week, c.exceptions, c.base) = (week, exceptions, self.base); }
        Ok(())
    }
    fn create_calendar(&mut self) -> Option<u32> {
        let name = self.new_name.trim().to_string();
        if name.is_empty() { self.error = "Type a name for the new calendar.".into(); return None; }
        if self.cals.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) { self.error = "There is already a calendar with that name.".into(); return None; }
        if let Err(e) = self.store() { self.error = e; return None; }
        let uid = self.cals.iter().map(|c| c.uid).max().unwrap_or(0) + 1;
        let mut c = self.new_copy.then(|| self.cals.iter().find(|c| c.uid == self.cur).cloned()).flatten().unwrap_or_else(|| WorkCalendar::standard(uid));
        (c.uid, c.name) = (uid, name);
        if self.new_copy && c.base.is_some() { let res = Cal::resolve(&self.cals, self.cur); for d in 0..7 { c.week[d] = Some(res.periods(sun_day(d)).clone()); } c.base = None; }
        self.cals.push(c); self.new_name.clear(); self.error.clear(); Some(uid)
    }
}

// ---- Dialog kit ----

pub(crate) const PAD: f32 = 24.0;
const LABEL_W: f32 = 128.0;
const ROW_H: f32 = 32.0;
pub(crate) struct Shown<R> { pub inner: R, pub closed: bool }
pub(crate) fn narrow(ctx: &Context) -> bool { ctx.content_rect().width() < crate::modern::COMPACT_W }

pub(crate) fn dialog<R>(ctx: &Context, id: &str, width: f32, title: &str, subtitle: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> Shown<R> {
    let (t, sw) = (th(), ctx.content_rect().width() - if narrow(ctx) { 16.0 } else { 48.0 });
    let (width, mut x_clicked) = (width.min(sw).max(280.0f32.min(sw)), false);
    let frame = Frame::NONE.fill(t.raised).stroke(Stroke::new(1.0, if t.dark { t.line_strong } else { t.line })).corner_radius(14.0)
        .shadow(epaint::Shadow { offset: [0, 20], blur: 56, spread: 0, color: Color32::from_black_alpha(if t.dark { 170 } else { 46 }) });
    let r = Modal::new(Id::new(id)).backdrop_color(Color32::from_black_alpha(if t.dark { 150 } else { 72 })).frame(frame).show(ctx, |ui| {
        ui.set_width(width); ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        Frame::NONE.inner_margin(Margin { left: PAD as i8, right: 14, top: 20, bottom: 14 }).show(ui, |ui| {
            ui.set_width(width - PAD - 14.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(width - PAD - 54.0); ui.label(RichText::new(title).font(display(19.0)).color(t.ink));
                    if let Some(s) = subtitle { ui.add_space(4.0); ui.label(RichText::new(s).font(rg(13.0)).color(t.ink2)); }
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| if icon_tile(ui, Icon::Close, "Close (Esc)", false).clicked() { x_clicked = true; });
            });
        });
        add(ui)
    });
    Shown { closed: r.should_close() || x_clicked, inner: r.inner }
}
pub(crate) fn body<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let w = ui.max_rect().width();
    Frame::NONE.inner_margin(Margin { left: PAD as i8, right: PAD as i8, top: 2, bottom: 20 }).show(ui, |ui| {
        ui.set_width(w - 2.0 * PAD); let s = ui.spacing_mut();
        (s.item_spacing, s.interact_size.y, s.button_padding, s.combo_height) = (vec2(8.0, 10.0), ROW_H, vec2(12.0, 6.0), 320.0);
        add(ui)
    }).inner
}
pub(crate) fn footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (t, w) = (th(), ui.max_rect().width());
    let r = Frame::NONE.fill(if t.dark { mix(t.raised, t.bg, 0.35) } else { t.sunken })
        .corner_radius(CornerRadius { nw: 0, ne: 0, sw: 14, se: 14 }).inner_margin(Margin::symmetric(PAD as i8, 14)).show(ui, |ui| {
            ui.set_width(w - 2.0 * PAD); ui.spacing_mut().item_spacing = vec2(10.0, 0.0); ui.with_layout(Layout::right_to_left(Align::Center), add).inner
        });
    ui.painter().hline(r.response.rect.x_range(), r.response.rect.top(), Stroke::new(1.0, t.line)); r.inner
}
fn field(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    if narrow(ui.ctx()) {
        if !label.is_empty() { ui.label(RichText::new(label).font(md(13.0)).color(th().ink2)); ui.add_space(-4.0); }
        ui.horizontal_wrapped(|ui| { ui.spacing_mut().item_spacing.x = 8.0; add(ui); }); return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(LABEL_W, ROW_H), Sense::hover());
        if !label.is_empty() { let g = crate::modern::trunc(ui.painter(), label, md(13.5), th().ink2, LABEL_W - 12.0); ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, th().ink2); }
        add(ui);
    });
}
fn text_field(ui: &mut Ui, label: &str, val: &mut String, w: f32, ph: &str, h: &str) {
    field(ui, label, |ui| { let te = input(val).desired_width(w); ui.add(if ph.is_empty() { te } else { te.hint_text(ph) }); if !h.is_empty() { hint(ui, h); } });
}
pub(crate) fn hint(ui: &mut Ui, text: &str) { ui.label(RichText::new(text).font(rg(12.5)).color(th().ink3)); }
pub(crate) fn para(ui: &mut Ui, text: &str) { ui.label(RichText::new(text).font(rg(14.0)).color(th().ink2)); }
fn col_head(ui: &mut Ui, text: &str) { ui.label(RichText::new(text).font(md(12.0)).color(th().ink3)); }
pub(crate) fn input(text: &mut String) -> TextEdit<'_> { TextEdit::singleline(text).font(rg(14.0)).margin(Margin::symmetric(10, 0)).min_size(vec2(0.0, ROW_H)).vertical_align(Align::Center) }
fn cell(text: &mut String, w: f32) -> TextEdit<'_> { input(text).desired_width(w).min_size(vec2(w, ROW_H)) }
fn sunken_card(margin: Margin) -> Frame { let t = th(); Frame::NONE.fill(t.sunken).stroke(Stroke::new(1.0, t.line)).corner_radius(10.0).inner_margin(margin) }
fn icon_heading(ui: &mut Ui, ic: Icon, c: Color32, text: RichText) { ui.horizontal(|ui| { let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover()); icon(ui.painter(), ic, r.center(), 15.0, c); ui.label(text); }); }
pub(crate) fn section(ui: &mut Ui, title: &str, desc: Option<&str>) {
    ui.add_space(6.0); let r = ui.available_rect_before_wrap(); ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, th().line));
    ui.add_space(12.0); ui.label(RichText::new(title).font(sb(14.0)).color(th().ink)); if let Some(d) = desc { ui.add_space(-6.0); hint(ui, d); }
}
pub(crate) fn error_banner(ui: &mut Ui, text: &str) {
    if text.is_empty() { return; }
    let t = th();
    Frame::NONE.fill(t.danger_soft).corner_radius(8.0).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| { ui.set_width(ui.available_width()); icon_heading(ui, Icon::Alert, t.danger, RichText::new(text).font(md(13.5)).color(t.danger)); });
}
#[derive(Clone, Copy, PartialEq)] pub(crate) enum Btn { Primary, Secondary, Ghost }
pub(crate) fn btn(ui: &mut Ui, label: &str, kind: Btn) -> Response {
    let (t, g) = (th(), ui.painter().layout_no_wrap(label.into(), md(14.0), Color32::PLACEHOLDER));
    let (rect, resp) = ui.allocate_exact_size(vec2(if kind == Btn::Ghost { g.size().x + 20.0 } else { (g.size().x + 32.0).max(84.0) }, ROW_H + 2.0), Sense::click());
    let hov = resp.hovered() && ui.is_enabled();
    let (fill, stroke, ink) = match kind {
        Btn::Primary => (if hov { t.accent_hover } else { t.accent }, Stroke::NONE, t.on_accent),
        Btn::Secondary => (if hov { t.hover } else { t.surface }, Stroke::new(1.0, if hov { mix(t.line_strong, t.ink3, 0.4) } else { t.line_strong }), t.ink),
        Btn::Ghost => (if hov { t.accent_soft } else { Color32::TRANSPARENT }, Stroke::NONE, t.accent_ink),
    };
    let p = ui.painter(); p.rect(rect, 8.0, fill, stroke, StrokeKind::Inside); p.galley(rect.center() - g.size() / 2.0, g, ink);
    if resp.has_focus() { p.rect_stroke(rect.expand(2.0), 10.0, Stroke::new(2.0, mix(t.accent, t.raised, 0.5)), StrokeKind::Outside); }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
fn icon_tile(ui: &mut Ui, ic: Icon, tip: &str, danger: bool) -> Response {
    let (t, (rect, resp)) = (th(), ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click()));
    let hov = resp.hovered(); if hov { ui.painter().rect_filled(rect, 7.0, if danger { t.danger_soft } else { t.hover }); }
    icon(ui.painter(), ic, rect.center(), 14.0, if hov && danger { t.danger } else if hov { t.ink } else { t.ink3 }); resp.on_hover_text(tip)
}
fn icon_btn(ui: &mut Ui, ic: Icon, tip: &str) -> Response { icon_tile(ui, ic, tip, ic == Icon::Trash || ic == Icon::Close) }
pub(crate) fn check(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (t, g) = (th(), ui.painter().layout_no_wrap(label.into(), rg(14.0), th().ink));
    let (rect, mut resp) = ui.allocate_exact_size(vec2(27.0 + g.size().x, 26.0), Sense::click());
    if resp.clicked() { *on = !*on; resp.mark_changed(); }
    let (hov, b, p) = (resp.hovered() && ui.is_enabled(), Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), vec2(18.0, 18.0)), ui.painter());
    if *on {
        p.rect_filled(b, 5.0, if hov { t.accent_hover } else { t.accent });
        let pt = |x, y| pos2(b.left() + b.width() * x, b.top() + b.height() * y);
        p.add(epaint::PathShape::line(vec![pt(0.26, 0.52), pt(0.43, 0.68), pt(0.75, 0.34)], Stroke::new(2.0, t.on_accent)));
    } else { p.rect(b, 5.0, ui.visuals().text_edit_bg_color(), Stroke::new(1.0, if hov { t.ink3 } else { t.line_strong }), StrokeKind::Inside); }
    p.galley(pos2(b.right() + 9.0, rect.center().y - g.size().y / 2.0), g, t.ink); resp.on_hover_cursor(CursorIcon::PointingHand)
}
pub(crate) fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let t = th();
    let gs: Vec<_> = options.iter().map(|(_, l)| ui.painter().layout_no_wrap((*l).into(), md(13.5), Color32::PLACEHOLDER)).collect();
    let ws: Vec<f32> = gs.iter().map(|g| g.size().x + 26.0).collect();
    let (outer, _) = ui.allocate_exact_size(vec2(ws.iter().sum::<f32>() + 6.0, ROW_H), Sense::hover());
    ui.painter().rect_filled(outer, 9.0, t.chip);
    let (mut x, mut changed) = (outer.left() + 3.0, false);
    for (k, ((v, _), g)) in options.iter().zip(gs).enumerate() {
        let r = Rect::from_min_size(pos2(x, outer.top() + 3.0), vec2(ws[k], ROW_H - 6.0)); x += ws[k];
        let resp = ui.interact(r, ui.id().with(("seg", k, outer.left() as i32, outer.top() as i32)), Sense::click());
        let sel = *value == *v; if resp.clicked() && !sel { *value = *v; changed = true; }
        if sel { ui.painter().rect(r, 7.0, if t.dark { t.line_strong } else { t.surface }, Stroke::new(1.0, if t.dark { Color32::TRANSPARENT } else { t.line }), StrokeKind::Inside); }
        ui.painter().galley(r.center() - g.size() / 2.0, g, if sel || resp.hovered() { t.ink } else { t.ink2 });
    }
    changed
}
fn tabs(ui: &mut Ui, cur: &mut usize, items: &[(usize, &str)]) {
    let (t, (row, _)) = (th(), ui.allocate_exact_size(vec2(ui.max_rect().width(), 38.0), Sense::hover()));
    ui.painter().hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, t.line));
    let mut x = row.left() + PAD;
    for &(k, label) in items {
        let (sel, g) = (*cur == k, ui.painter().layout_no_wrap(label.into(), md(14.0), Color32::PLACEHOLDER));
        let r = Rect::from_min_size(pos2(x, row.top()), vec2(g.size().x + 4.0, row.height()));
        let resp = ui.interact(r.expand2(vec2(8.0, 0.0)), ui.id().with(("tab", k)), Sense::click()); if resp.clicked() { *cur = k; }
        ui.painter().galley(pos2(r.left() + 2.0, r.center().y - g.size().y / 2.0 - 2.0), g, if sel || resp.hovered() { t.ink } else { t.ink2 });
        if sel { ui.painter().rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - 2.5), pos2(r.right(), r.bottom())), 1.5, t.accent); }
        x = r.right() + 22.0;
    }
    ui.add_space(16.0);
}
pub(crate) fn date_field(ui: &mut Ui, text: &mut String, id: &str, today: NaiveDate) {
    ui.spacing_mut().item_spacing.x = 6.0; ui.add(input(text).desired_width(170.0).hint_text("no date"));
    let (t, (rect, resp)) = (th(), ui.allocate_exact_size(vec2(ROW_H, ROW_H), Sense::click()));
    let (open, hov) = (Popup::is_id_open(ui.ctx(), Popup::default_response_id(&resp)), resp.hovered() && ui.is_enabled());
    ui.painter().rect(rect, 7.0, if open { t.accent_soft } else if hov { t.hover } else { t.surface }, Stroke::new(1.0, if open { t.accent } else { t.line_strong }), StrokeKind::Inside);
    icon(ui.painter(), Icon::Calendar, rect.center(), 15.0, if open { t.accent_ink } else { t.ink2 });
    Popup::menu(&resp.on_hover_text("Pick the day on a calendar")).show(|ui| {
        let cur = parse_date(text).or_else(|| parse_datetime(text).map(|x| x.0));
        if let Some(d) = crate::easy::date_picker_ui(ui, Id::new(("dlg_date", id)), cur, today, None) { *text = fmt_date_short(d); ui.close(); }
    });
}
pub(crate) fn note_box(ui: &mut Ui, ic: Icon, title: &str, lines: &[String]) {
    let t = th();
    sunken_card(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width()); ui.spacing_mut().item_spacing.y = 4.0;
        icon_heading(ui, ic, t.accent, RichText::new(title).font(sb(13.5)).color(t.ink));
        Frame::NONE.inner_margin(Margin { left: 24, right: 0, top: 0, bottom: 0 }).show(ui, |ui| { ui.spacing_mut().item_spacing.y = 4.0; for line in lines { ui.label(RichText::new(line).font(rg(13.5)).color(t.ink2)); } });
    });
}
pub(crate) fn stat(ui: &mut Ui, w: f32, caption: &str, value: &str) {
    let t = th();
    sunken_card(Margin::symmetric(12, 10)).show(ui, |ui| { ui.set_width(w - 26.0); ui.vertical(|ui| { ui.spacing_mut().item_spacing.y = 3.0; ui.label(RichText::new(caption).font(md(12.0)).color(t.ink3)); ui.add(Label::new(RichText::new(value).font(sb(15.0)).color(t.ink)).truncate()); }); });
}
fn combo<T: PartialEq + Copy, S: AsRef<str>>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, val: &mut T, width: f32, items: &[(T, S)], fallback: &str) {
    let cur = items.iter().find(|(v, _)| v == val).map(|(_, l)| l.as_ref()).unwrap_or(fallback);
    ComboBox::from_id_salt(id).selected_text(cur).width(width).show_ui(ui, |ui| for (v, l) in items { ui.selectable_value(val, *v, l.as_ref()); });
}
fn pick_combo<T>(ui: &mut Ui, id: &str, prompt: &str, width: f32, items: impl IntoIterator<Item = (T, String)>) -> Option<T> {
    let mut out = None;
    ComboBox::from_id_salt(id).selected_text(RichText::new(prompt).color(th().ink2)).width(width).show_ui(ui, |ui| for (v, l) in items { if ui.selectable_label(false, l).clicked() { out = Some(v); } });
    out
}
fn scroll_body(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, max_h: f32, fixed: bool, add: impl FnOnce(&mut Ui)) {
    let mut sa = ScrollArea::vertical().max_height(max_h).auto_shrink([false, !fixed]).id_salt(id);
    if fixed { sa = sa.min_scrolled_height(max_h); } sa.show(ui, add);
}
fn fixed_label(ui: &mut Ui, w: f32, text: RichText) { ui.allocate_ui_with_layout(vec2(w, ROW_H), Layout::left_to_right(Align::Center), |ui| { ui.set_min_width(w); ui.add(Label::new(text).truncate()); }); }
fn editable_table<T>(ui: &mut Ui, id: &str, gap: f32, cols: &[&str], rows: &mut Vec<T>, del_tip: &str, mut row_ui: impl FnMut(&mut Ui, usize, &mut T)) {
    Grid::new(id).num_columns(cols.len() + 1).spacing([gap, 8.0]).show(ui, |ui| {
        for c in cols { col_head(ui, c); } ui.label(""); ui.end_row();
        let mut remove = None;
        for (k, row) in rows.iter_mut().enumerate() { row_ui(ui, k, row); if icon_btn(ui, Icon::Trash, del_tip).clicked() { remove = Some(k); } ui.end_row(); }
        if let Some(k) = remove { rows.remove(k); }
    });
}
fn enter_input(ui: &mut Ui, label: &str, text: &mut String, ok: &mut bool) { field(ui, label, |ui| if ui.add(input(text).desired_width(300.0)).lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) { *ok = true; }); }
fn close_dialog(ctx: &Context, id: &str, width: f32, title: &str, sub: Option<&str>, add_body: impl FnOnce(&mut Ui), add_footer: impl FnOnce(&mut Ui) -> bool) -> bool {
    let r = dialog(ctx, id, width, title, sub, |ui| { body(ui, add_body); footer(ui, add_footer) }); !(r.inner || r.closed)
}
fn ok_cancel_dialog(ctx: &Context, id: &str, width: f32, title: &str, sub: Option<&str>, ok_label: &str, keep: &mut bool, add: impl FnOnce(&mut Ui, &mut bool)) -> bool {
    let (mut ok, mut cancel) = (false, false);
    let r = dialog(ctx, id, width, title, sub, |ui| { body(ui, |ui| add(ui, &mut ok)); footer(ui, |ui| { if btn(ui, ok_label, Btn::Primary).clicked() { ok = true; } cancel = btn(ui, "Cancel", Btn::Secondary).clicked(); }); });
    if !ok && (cancel || r.closed) { *keep = false; } ok
}

const SHORTCUTS: &[(&str, &str)] = &[
    ("⌘K", "Command palette: find any command or task"), ("⌘F", "Search the task list"), ("⌘1 … ⌘8", "Switch views (Grid … People)"), ("⌘\\", "Show or hide the sidebar"),
    ("Type on a row", "Rename the selected task"), ("Enter / F2", "Edit the selected task's name"), ("Tab / ⇧Tab", "Indent / outdent (also ⌥⇧→ / ⌥⇧←)"), ("⌥⇧↑ / ⌥⇧↓", "Move the task up / down"),
    ("Insert / ⌘I", "Insert a task"), ("⌘L / ⌘F2", "Link the selected tasks"), ("⇧⌘F2", "Remove links"), ("⇧F2 / double-click", "Task details"), ("Delete", "Delete the selected tasks"),
    ("⌘C / ⌘X / ⌘V", "Copy / cut / paste tasks"), ("⌘D", "Duplicate the selected tasks"), ("⌘A", "Select all tasks"), ("Esc", "Clear the selection"),
    ("⌃⇧F5", "Scroll to the selected task"), ("⌘Z / ⇧⌘Z", "Undo / redo"), ("⌘+ / ⌘−", "Zoom the timescale"), ("⌘S / ⇧⌘S", "Save / save as"), ("⌘N / ⌘O", "New / open"), ("F1", "This help"),
];

impl PlanApp {
    pub fn show_dialogs(&mut self, ctx: &Context) {
        let Some(mut d) = self.dialog.take() else { return };
        let mut keep = true;
        if matches!(d, Dialog::Forecast(_) | Dialog::History(_) | Dialog::Compare(_) | Dialog::Merge(_) | Dialog::Report(_) | Dialog::Rescue(_)) { keep = self.show_power_dialog(ctx, &mut d); }
        match &mut d {
            Dialog::Forecast(_) | Dialog::History(_) | Dialog::Compare(_) | Dialog::Merge(_) | Dialog::Report(_) | Dialog::Rescue(_) => {}
            Dialog::Message { title: t, text } => keep = close_dialog(ctx, "msg", 440.0, t, None, |ui| para(ui, text), |ui| btn(ui, "OK", Btn::Primary).clicked()),
            Dialog::ShareLink { link, copied } => {
                let long = link.len() > crate::share::LONG_LINK;
                keep = close_dialog(ctx, "share", 520.0, "Share a link", Some("Anyone who opens it sees a copy of this plan in their browser, with nothing to install."), |ui| {
                    let (mut shown, w) = (link.as_str(), ui.available_width());
                    let f = ui.add(TextEdit::singleline(&mut shown).font(rg(13.0)).margin(Margin::symmetric(10, 0)).min_size(vec2(w, ROW_H)).vertical_align(Align::Center));
                    if f.gained_focus() { if let Some(mut st) = TextEdit::load_state(ui.ctx(), f.id) { st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(link.chars().count())))); st.store(ui.ctx(), f.id); } }
                    ui.add_space(12.0);
                    let mut lines: Vec<String> = ["The plan travels inside the link itself: nothing is uploaded or kept online.", "Anyone with the link can see everything in the plan, including notes and people.", "It's a snapshot: changes made after now need a new link."].into_iter().map(Into::into).collect();
                    if long { lines.push(format!("This link is long ({} characters). Some chat and email apps cut long links off; if it doesn't open, send the .plandeck file instead.", link.len())); }
                    note_box(ui, if long { Icon::Alert } else { Icon::Info }, "How the link works", &lines);
                }, |ui| {
                    if btn(ui, if *copied { "Copied" } else { "Copy link" }, Btn::Primary).clicked() { ui.ctx().copy_text(link.clone()); *copied = true; }
                    btn(ui, "Close", Btn::Secondary).clicked()
                });
                if *copied && !self.status.starts_with("Link copied") { self.status = "Link copied – paste it into a message or email".into(); }
            }
            Dialog::GetDesktop => {
                let os = crate::storage::desktop_os();
                keep = close_dialog(ctx, "desktop", 520.0, "Get PlanDeck for your desktop", Some("You're using PlanDeck in the browser. The desktop app is the same planner, with a few things a web page can't do."), |ui| {
                    let t = th(); ui.spacing_mut().item_spacing.y = 12.0;
                    for (ic, title, text) in [
                        (Icon::Save, "Saves right into your files", "Save writes the .mpp or .plandeck file you opened, instead of downloading a new copy each time."),
                        (Icon::Clock, "Auto save and a time machine", "Changes are saved as you work, and earlier versions of a plan are kept to go back to."),
                        (Icon::Chat, "The Assistant", "Ask Claude to build or change your plan in plain words."),
                        (Icon::Folder, "Its own window, offline", "Opens from your Dock, Start menu or a double-click on a project file, with or without the internet."),
                    ] {
                        ui.horizontal_top(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 17.0, t.accent_soft); icon(ui.painter(), ic, r.center(), 16.0, t.accent); ui.add_space(6.0);
                            ui.vertical(|ui| { ui.spacing_mut().item_spacing.y = 2.0; ui.label(RichText::new(title).font(sb(14.0)).color(t.ink)); ui.add(Label::new(RichText::new(text).font(rg(13.5)).color(t.ink2)).wrap()); });
                        });
                    }
                    hint(ui, "You can come back to this any time from Help (the ? button).");
                }, |ui| {
                    if btn(ui, &os.map_or_else(|| "Download PlanDeck".to_string(), |os| format!("Download for {os}")), Btn::Primary).clicked() { crate::update::open_page(crate::update::RELEASES_PAGE); return true; }
                    btn(ui, "Keep using the browser", Btn::Secondary).clicked()
                });
            }
            Dialog::About => keep = close_dialog(ctx, "about", 560.0, "PlanDeck", Some("Plan tasks, link them, assign people and follow progress on a Gantt chart."), |ui| {
                scroll_body(ui, "aboutscroll", (ui.ctx().content_rect().height() - 260.0).clamp(200.0, 520.0), false, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let bullet = |ui: &mut Ui, s: &str| ui.horizontal_top(|ui| { ui.label(RichText::new("•").font(rg(14.0)).color(th().ink3)); ui.add(Label::new(RichText::new(s).font(rg(14.0)).color(th().ink2)).wrap()); });
                    ui.label(RichText::new(format!("Version {}", crate::update::CURRENT)).font(rg(13.0)).color(th().ink3));
                    ui.add_space(4.0); ui.label(RichText::new("Files").font(sb(14.0)).color(th().ink));
                    for s in [
                        "Opens Microsoft Project .mpp files (Project 2000 to current), .mpt templates, .mpx files, Project XML files and CSV or TSV task lists from a spreadsheet.",
                        "Reads tasks, outline, dates, durations, % complete, links, resources, assignments, notes, custom fields, calendars (work weeks and exceptions), constraints, deadlines, actual dates and assignment units and work.",
                        "Saves as .mpp (Project 2010 format), .mpt, .mpx, Project XML or .plandeck, and exports CSV and iCalendar (.ics) files.",
                    ] { bullet(ui, s); }
                    section(ui, "Getting around", None);
                    bullet(ui, &crate::modern::keys("Press ⌘K to find any command or task by typing; ⌘F searches the task list."));
                    for s in [
                        "Select a row and just start typing to rename it; Enter edits, Tab moves to the next cell.",
                        "Click the circle in front of a task to mark it complete. Right-click a task for more.",
                        "In the Grid, Filter, Sort and Group narrow and rearrange the list; save the combination as a view to come back to it.",
                        "Type a whole sentence as a new task: \"Bake cake 2 days after Buy flour @Sam\".",
                        "Simple mode (in the sidebar) shows just the basics in everyday words; turn it off for every Microsoft Project tool.",
                    ] { bullet(ui, s); }
                    section(ui, "Keyboard shortcuts", None);
                    let t = th();
                    for (k, v) in SHORTCUTS {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(160.0, 24.0), Sense::hover());
                            let g = ui.painter().layout_no_wrap(crate::modern::keys(k), md(12.0), t.ink);
                            let chip = Rect::from_min_size(pos2(r.left(), r.center().y - 11.0), vec2(g.size().x + 14.0, 22.0));
                            ui.painter().rect(chip, 6.0, t.chip, Stroke::new(1.0, t.line), StrokeKind::Inside); ui.painter().galley(chip.center() - g.size() / 2.0, g, t.ink);
                            ui.label(RichText::new(*v).font(rg(13.5)).color(t.ink2));
                        });
                    }
                });
            }, |ui| {
                let close = btn(ui, "Close", Btn::Primary).clicked();
                if btn(ui, "Show the tips again", Btn::Secondary).clicked() { self.actions.push(Action::ShowTips); return true; }
                if ON_WEB && btn(ui, "Get the desktop app", Btn::Ghost).clicked() { self.actions.push(Action::GetDesktop); return true; }
                close
            }),
            Dialog::SaveView { name, error } => if ok_cancel_dialog(ctx, "saveview", 480.0, "Save view", Some("Keep this filter, sort and grouping so you can come back to it."), "Save view", &mut keep, |ui, ok| { enter_input(ui, "Name", name, ok); if !error.is_empty() { para(ui, error); } }) {
                if name.trim().is_empty() { *error = "Give the view a name.".into(); } else { self.save_grid_view(name); keep = false; }
            },
            Dialog::SaveAs { name, ext, then } => {
                let fmts: Vec<_> = crate::app::SAVE_FORMATS.iter().map(|&(l, e)| (e, l)).collect();
                if ok_cancel_dialog(ctx, "saveas", 520.0, "Save as", Some("The project downloads to your computer."), "Download", &mut keep, |ui, ok| { enter_input(ui, "File name", name, ok); field(ui, "Format", |ui| combo(ui, "saveasfmt", ext, 300.0, &fmts, "")); }) {
                    let stem = name.trim().trim_end_matches(&format!(".{ext}")).to_string();
                    if !stem.is_empty() { keep = false; if self.save_to(std::path::PathBuf::from("/opened").join(format!("{stem}.{ext}"))) { if let Some(a) = then.take() { self.run_unguarded(a); } } }
                }
            }
            Dialog::ConfirmDiscard { then, why } => {
                let (name, why) = (self.display_name(), why.clone());
                let r = dialog(ctx, "confirm", 440.0, "Save changes?", None, |ui| {
                    body(ui, |ui| { if let Some(w) = &why { para(ui, w); } para(ui, &format!("Do you want to save the changes you made to “{name}”? Your changes will be lost if you don't save them.")); });
                    footer(ui, |ui| {
                        let mut c = 0u8;
                        if btn(ui, "Save", Btn::Primary).clicked() { c = 1; } if btn(ui, "Cancel", Btn::Secondary).clicked() { c = 3; }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| if btn(ui, "Don't save", Btn::Secondary).clicked() { c = 2; }); c
                    })
                });
                match if r.closed && r.inner == 0 { 3 } else { r.inner } {
                    1 => { keep = false; let then = then.clone(); if self.save() { self.dirty = false; self.run_unguarded(then); } else if let Some(Dialog::SaveAs { then: a, .. }) = &mut self.dialog { *a = Some(then); } }
                    2 => { keep = false; self.dirty = false; self.clear_recovery(); self.run_unguarded(then.clone()); }
                    3 => keep = false, _ => {}
                }
            }
            Dialog::ProjectInfo(st) => {
                let (stats, bases, n_tasks, n_res) = (self.stats(), base_cals(&self.proj.calendars, None), self.proj.tasks.len(), self.proj.resources.len());
                let days = self.proj.calendar().work_between(stats.start, stats.finish) as f64 / self.proj.minutes_per_day.max(1) as f64;
                if ok_cancel_dialog(ctx, "projinfo", 560.0, "Project Information", Some("Settings and totals for the whole project."), "OK", &mut keep, |ui, _| {
                    let wide = (ui.available_width() - LABEL_W - 8.0).min(360.0);
                    for (l, v, w, ph, h) in [("Name", &mut st.name, wide, "", ""), ("Manager", &mut st.manager, wide, "", ""), ("Start date", &mut st.start, 170.0, "", "e.g. 2026-12-07"), ("Status date", &mut st.status_date, 170.0, "NA", "NA for none")] { text_field(ui, l, v, w, ph, h); }
                    field(ui, "Calendar", |ui| combo(ui, "projcal", &mut st.calendar, 220.0, &bases, ""));
                    text_field(ui, "Currency", &mut st.currency, 64.0, "", ""); section(ui, "Statistics", None);
                    let w = ((ui.available_width() - 20.0) / 3.0).floor();
                    let figs = [("Start", fmt_date(stats.start)), ("Finish", fmt_date(stats.finish)), ("Duration", format!("{} days", fmt_num((days * 10.0).round() / 10.0))), ("Work", format!("{} hrs", fmt_num(stats.work.round()))), ("Cost", money(stats.cost, &st.currency)), ("Complete", format!("{:.0}%", stats.pct * 100.0))];
                    for row in figs.chunks(3) { ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 10.0; for (c, v) in row { stat(ui, w, c, v); } }); }
                    hint(ui, &format!("{n_tasks} tasks · {n_res} resources")); error_banner(ui, &st.error);
                }) {
                    let s = st.status_date.trim();
                    let status = if s.is_empty() || s.eq_ignore_ascii_case("na") { Ok(None) } else { parse_date(s).map(Some).ok_or(()) };
                    match (parse_date(&st.start), status) {
                        (None, _) => st.error = "The start date isn't a date I can read.".into(),
                        (_, Err(())) => st.error = "The status date isn't a date I can read.".into(),
                        (Some(date), Ok(status)) => { self.checkpoint(); (self.proj.name, self.proj.manager, self.proj.currency, self.proj.calendar_uid, self.proj.start, self.proj.status_date) = (st.name.trim().into(), st.manager.trim().into(), st.currency.trim().into(), st.calendar, date, status); self.changed(); keep = false; }
                    }
                }
            }
            Dialog::WorkingTime(st) => {
                let owners: HashMap<u32, String> = self.proj.resources.iter().filter_map(|r| Some((r.calendar?, r.name.clone()))).collect();
                if ok_cancel_dialog(ctx, "worktime", 680.0, "Change Working Time", Some("Set the hours people work, and the days off."), "OK", &mut keep, |ui, _| {
                    scroll_body(ui, "wtscroll", (ui.ctx().content_rect().height() - 250.0).clamp(240.0, 620.0), false, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        let cal_items: Vec<(u32, String)> = st.cals.iter().map(|c| {
                            let mut s = c.name.clone();
                            if let Some(o) = owners.get(&c.uid) { if *o != c.name { s = format!("{s} ({o})"); } }
                            if c.uid == st.project_cal { s.push_str(" (Project Calendar)"); }
                            (c.uid, s)
                        }).collect();
                        let mut picked = st.cur; field(ui, "For calendar", |ui| combo(ui, "wtcal", &mut picked, 320.0, &cal_items, ""));
                        let mut switch_to = (picked != st.cur).then_some(picked);
                        let mut base_items: Vec<(Option<u32>, String)> = if owners.contains_key(&st.cur) { vec![] } else { vec![(None, "(none – a base calendar)".into())] };
                        base_items.extend(base_cals(&st.cals, Some(st.cur)).into_iter().map(|(u, n)| (Some(u), n)));
                        field(ui, "Base calendar", |ui| combo(ui, "wtbase", &mut st.base, 320.0, &base_items, "(none – a base calendar)"));
                        field(ui, "New calendar", |ui| {
                            ui.add(input(&mut st.new_name).hint_text("Name").desired_width(170.0)); check(ui, &mut st.new_copy, "Copy of this one");
                            if btn(ui, "Create", Btn::Secondary).clicked() { switch_to = st.create_calendar().or(switch_to); }
                        });
                        section(ui, "Work week", Some("Working times are ranges separated by commas, e.g. 08:00-12:00, 13:00-17:00."));
                        let can_inherit = st.base.is_some();
                        let modes: &[(u8, &str)] = if can_inherit { &[(0, "Use base calendar"), (1, "Nonworking"), (2, "Working times")] } else { &[(1, "Nonworking"), (2, "Working times")] };
                        Grid::new("week").num_columns(3).spacing([10.0, 8.0]).min_row_height(ROW_H).show(ui, |ui| {
                            for d in [1usize, 2, 3, 4, 5, 6, 0] {
                                fixed_label(ui, LABEL_W - 2.0, RichText::new(DAY_NAMES[d]).font(md(13.5)).color(th().ink2));
                                if !can_inherit && st.week_mode[d] == 0 { st.week_mode[d] = 2; }
                                combo(ui, ("wkmode", d), &mut st.week_mode[d], 170.0, modes, "");
                                let (ht, w) = (match st.week_mode[d] { 1 => "day off", 0 => "as base calendar", _ => "08:00-17:00" }, ui.available_width().max(200.0));
                                if st.week_mode[d] == 2 { ui.add(input(&mut st.week_text[d]).desired_width(w).hint_text(ht)); }
                                else { ui.add_enabled(false, input(&mut String::new()).desired_width(w).hint_text(ht)); }
                                ui.end_row();
                            }
                        });
                        section(ui, "Exceptions", Some("Days that differ from the work week, such as holidays. Leave the working times empty for a day off."));
                        if st.rows.is_empty() { hint(ui, "No exceptions yet."); } else {
                            let cw = ((ui.available_width() - 60.0) / 4.0).floor();
                            editable_table(ui, "exgrid", 8.0, &["Name", "Start", "Finish", "Working times"], &mut st.rows, "Delete this exception", |ui, _, r| {
                                ui.add(cell(&mut r.name, cw).hint_text("Holiday")); ui.add(cell(&mut r.from, cw)); ui.add(cell(&mut r.to, cw)); ui.add(cell(&mut r.times, cw).hint_text("nonworking"));
                            });
                        }
                        if btn(ui, "+  Add exception", Btn::Ghost).clicked() { st.rows.push(ExRow { name: String::new(), from: String::new(), to: String::new(), times: String::new() }); }
                        section(ui, "Options", Some("Used to turn days and weeks into hours."));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for (l, v) in [("Hours per day", &mut st.hours_day), ("Hours per week", &mut st.hours_week), ("Days per month", &mut st.days_month)] {
                                ui.label(RichText::new(l).font(md(13.5)).color(th().ink2)); ui.add(input(v).desired_width(64.0)); ui.add_space(12.0);
                            }
                        });
                        if let Some(uid) = switch_to.filter(|&u| u != st.cur) { match st.store() { Ok(()) => { st.load(uid); st.error.clear(); } Err(e) => st.error = e } }
                    });
                    error_banner(ui, &st.error);
                }) {
                    match (st.store(), (parse_pos_f64(&st.hours_day), parse_pos_f64(&st.hours_week), parse_pos_f64(&st.days_month))) {
                        (Err(e), _) => st.error = e,
                        (Ok(()), (Some(hd), Some(hw), Some(dm))) if hd <= 24.0 && hw <= 168.0 => {
                            self.checkpoint(); self.proj.calendars = st.cals.clone();
                            (self.proj.minutes_per_day, self.proj.minutes_per_week, self.proj.days_per_month) =
                                (((hd * 60.0).round() as i64).max(1), ((hw * 60.0).round() as i64).max(1), (dm.round() as i64).max(1));
                            self.changed(); keep = false;
                        }
                        _ => st.error = "Hours per day, hours per week and days per month must be positive numbers.".into(),
                    }
                }
            }
            Dialog::TaskInfo(st) => {
                let (simple, today) = (self.simple(), self.today);
                let ids: Vec<(usize, String)> = (0..self.proj.tasks.len()).filter(|&i| i != st.idx).map(|i| (i + 1, self.proj.tasks[i].name.clone())).collect();
                let res_list: Vec<(u32, String, ResKind)> = self.proj.resources.iter().map(|r| (r.uid, r.name.clone(), r.kind)).collect();
                let mut tcal_items = vec![(None, "None".to_string())];
                tcal_items.extend(base_cals(&self.proj.calendars, None).into_iter().map(|(u, n)| (Some(u), n)));
                let why = self.proj.index_of_uid(st.uid).map(|i| self.why_dates(i)).unwrap_or_default();
                if simple && st.tab == 3 { st.tab = 0; }
                let sub = format!("Task {} · ID {}", st.idx + 1, st.uid);
                let r = dialog(ctx, "taskinfo", 660.0, if simple { "Task details" } else { "Task Information" }, Some(&sub), |ui| {
                    tabs(ui, &mut st.tab, if simple { &[(0, "General"), (1, "Comes after"), (2, "Who"), (4, "Notes")] } else { &[(0, "General"), (1, "Predecessors"), (2, "Resources"), (3, "Advanced"), (4, "Notes")] });
                    body(ui, |ui| {
                        let (full, min_h) = (ui.available_width(), (ui.ctx().content_rect().height() - 330.0).clamp(220.0, 360.0));
                        text_field(ui, "Name", &mut st.name, full - LABEL_W - 8.0, "", "");
                        scroll_body(ui, ("tiscroll", st.tab), min_h, true, |ui| {
                            ui.spacing_mut().item_spacing.y = 10.0; ui.set_width(full - 4.0);
                            match st.tab {
                                0 => {
                                    if st.summary { note_box(ui, Icon::Info, "Summary task", &["Its dates and duration come from its subtasks.".into()]); }
                                    ui.add_enabled_ui(!st.summary, |ui| {
                                        text_field(ui, "Duration", &mut st.dur, 120.0, "", "e.g. 3d, 2w, 4h");
                                        for (l, v, id) in [("Start", &mut st.start, "start"), ("Finish", &mut st.finish, "finish")] { field(ui, l, |ui| date_field(ui, v, id, today)); }
                                        field(ui, if simple { "Done" } else { "% Complete" }, |ui| { ui.spacing_mut().slider_width = 200.0; ui.add(Slider::new(&mut st.pct, 0..=100).suffix("%").trailing_fill(true)); });
                                        if simple {
                                            field(ui, "Must be done by", |ui| { if st.deadline.trim().eq_ignore_ascii_case("na") { st.deadline.clear(); } date_field(ui, &mut st.deadline, "deadline", today); hint(ui, "optional"); });
                                        } else {
                                            for (l, v, w, ph, h) in [("Actual start", &mut st.actual_start, 210.0, "NA", ""), ("Actual finish", &mut st.actual_finish, 210.0, "NA", ""), ("Priority", &mut st.priority, 72.0, "", "0–1000")] { text_field(ui, l, v, w, ph, h); }
                                            field(ui, "Schedule mode", |ui| { segmented(ui, &mut st.manual, &[(false, "Auto scheduled"), (true, "Manually scheduled")]); });
                                        }
                                        field(ui, "", |ui| { check(ui, &mut st.milestone, if simple { "It's a milestone (a moment, no length)" } else { "Mark task as milestone" }); });
                                    });
                                    if !why.is_empty() { ui.add_space(2.0); note_box(ui, Icon::Info, "Why these dates?", &why); }
                                }
                                1 => {
                                    para(ui, "Tasks that must happen before this one.");
                                    if !st.preds.is_empty() {
                                        let (name_w, link_items) = ((ui.available_width() - 414.0).max(120.0), LinkType::ALL.map(|lt| (lt, lt.long_label())));
                                        editable_table(ui, "preds", 10.0, &["ID", "Task name", "Type", "Lag"], &mut st.preds, "Remove this link", |ui, k, row| {
                                            ui.add(cell(&mut row.id, 64.0));
                                            let name = row.id.trim().parse::<usize>().ok().and_then(|id| ids.iter().find(|x| x.0 == id)).map(|x| x.1.as_str()).unwrap_or("—");
                                            fixed_label(ui, name_w, RichText::new(name).font(rg(14.0)).color(th().ink));
                                            combo(ui, ("ptype", k), &mut row.kind, 190.0, &link_items, ""); ui.add(cell(&mut row.lag, 80.0).hint_text("0d"));
                                        });
                                    }
                                    ui.horizontal(|ui| if let Some(id) = pick_combo(ui, "addpred", "+  Add a task this depends on…", 320.0, ids.iter().map(|(id, n)| (*id, format!("{id}  {n}")))) {
                                        st.preds.push(PredRow { id: id.to_string(), kind: LinkType::FS, lag: String::new() });
                                    });
                                }
                                2 => {
                                    if res_list.is_empty() { note_box(ui, Icon::People, "No resources yet", &["Add them in the Resource Sheet, or type names in the Resource Names column.".into()]); }
                                    if !st.asg.is_empty() {
                                        let name_w = (ui.available_width() - 290.0).max(140.0);
                                        editable_table(ui, "asg", 10.0, &["Resource name", "Units", "Work"], &mut st.asg, "Remove", |ui, _, row| {
                                            let (name, kind) = res_list.iter().find(|r| r.0 == row.res).map(|r| (r.1.as_str(), r.2)).unwrap_or(("", ResKind::Work));
                                            fixed_label(ui, name_w, RichText::new(name).font(rg(14.0)).color(th().ink)); ui.add(cell(&mut row.units, 100.0));
                                            if kind == ResKind::Work { ui.add(cell(&mut row.work, 120.0)); } else { ui.label(""); }
                                        });
                                    }
                                    if !res_list.is_empty() {
                                        let avail = res_list.iter().filter(|(u, _, _)| !st.asg.iter().any(|a| a.res == *u)).map(|(u, n, k)| ((*u, *k), n.clone()));
                                        if let Some((uid, kind)) = pick_combo(ui, "addres", if simple { "+  Add a person…" } else { "+  Add a resource…" }, 320.0, avail) {
                                            st.asg.push(AsgRow { res: uid, units: if kind == ResKind::Material { "1" } else { "100%" }.into(), work: String::new(), orig_work: String::new() });
                                        }
                                    }
                                }
                                3 => {
                                    field(ui, "Constraint type", |ui| combo(ui, "ctype", &mut st.ctype, 220.0, &ConstraintType::ALL.map(|c| (c, c.label())), ""));
                                    field(ui, "Constraint date", |ui| { ui.add_enabled_ui(st.ctype.needs_date(), |ui| date_field(ui, &mut st.cdate, "cdate", today)); });
                                    field(ui, "Deadline", |ui| date_field(ui, &mut st.deadline, "deadline", today));
                                    ui.add_enabled_ui(!st.summary, |ui| {
                                        field(ui, "Calendar", |ui| combo(ui, "tcal", &mut st.calendar, 220.0, &tcal_items, "None"));
                                        field(ui, "", |ui| { ui.add_enabled_ui(st.calendar.is_some(), |ui| check(ui, &mut st.ignore_res_cal, "Scheduling ignores resource calendars")); });
                                        field(ui, "Task type", |ui| combo(ui, "ttype", &mut st.task_type, 220.0, &TaskType::ALL.map(|k| (k, k.label())), ""));
                                        field(ui, "", |ui| { ui.add_enabled_ui(st.task_type != TaskType::FixedWork, |ui| check(ui, &mut st.effort_driven, "Effort driven")); });
                                    });
                                }
                                _ => { ui.add(TextEdit::multiline(&mut st.notes).font(rg(14.0)).margin(Margin::same(12)).desired_width(ui.available_width()).min_size(vec2(0.0, min_h - 8.0)).hint_text("Write anything about this task…")); }
                            }
                        });
                        error_banner(ui, &st.error);
                    });
                    footer(ui, |ui| (btn(ui, "OK", Btn::Primary).clicked(), btn(ui, "Cancel", Btn::Secondary).clicked()))
                });
                if r.inner.1 || r.closed { keep = false; }
                else if r.inner.0 { match self.apply_task_info(st) { Ok(()) => keep = false, Err(e) => st.error = e } }
            }
        }
        if keep && self.dialog.is_none() { self.dialog = Some(d); }
    }

    fn apply_task_info(&mut self, st: &TaskInfoState) -> Result<(), String> {
        let i = self.proj.index_of_uid(st.uid).ok_or("The task no longer exists.")?;
        let mut p = self.proj.clone();
        let pred_text = st.preds.iter().filter(|r| !r.id.trim().is_empty()).map(|r| {
            let l = r.lag.trim();
            let lag = if l.is_empty() || l == "0" { String::new() } else if l.starts_with(['-', '+']) { l.into() } else { format!("+{l}") };
            format!("{}{}{}", r.id.trim(), r.kind.label(), lag)
        }).collect::<Vec<_>>().join(",");
        let preds = p.parse_preds(i, &pred_text)?;
        let priority: u32 = st.priority.trim().parse().ok().filter(|&v| v <= 1000).ok_or("The priority must be a whole number from 0 to 1000.")?;
        let ctype_changed = st.ctype != st.orig.6 || st.cdate.trim() != st.orig.7;
        {
            let t = &mut p.tasks[i];
            (t.name, t.notes, t.preds, t.priority, t.deadline) = (st.name.trim().into(), st.notes.clone(), preds, priority, None);
            if !t.summary { (t.task_type, t.effort_driven, t.calendar, t.ignore_resource_calendar) = (st.task_type, st.task_type == TaskType::FixedWork || st.effort_driven, st.calendar, st.calendar.is_some() && st.ignore_res_cal); }
        }
        let cal = p.task_calendar(&p.tasks[i]);
        p.tasks[i].deadline = read_dt(&st.deadline, &cal, true, "deadline")?;
        if ctype_changed {
            let date = if st.ctype.needs_date() { Some(read_dt(&st.cdate, &cal, st.ctype.on_finish(), "constraint date")?.ok_or("This constraint type needs a date.")?) } else { None };
            p.set_constraint(i, st.ctype, date);
        }
        if !p.tasks[i].summary {
            let pairs: Vec<(u32, f64)> = st.asg.iter().map(|row| {
                let mat = p.res_by_uid(row.res).is_some_and(|r| r.kind == ResKind::Material);
                let t = row.units.trim().trim_end_matches('%').trim().replace(',', ".");
                let v: f64 = if t.is_empty() { if mat { 1.0 } else { 100.0 } } else { t.parse().map_err(|_| format!("The units '{}' aren't a number.", row.units.trim()))? };
                let units = if mat { v } else { v / 100.0 };
                if units < 0.0 { Err("Units can't be negative.".to_string()) } else { Ok((row.res, units)) }
            }).collect::<Result<_, String>>()?;
            p.set_assignments(i, &pairs);
            for row in st.asg.iter().filter(|r| r.work.trim() != r.orig_work.trim() && !r.work.trim().is_empty()) {
                let w = p.parse_work(&row.work).ok_or_else(|| format!("The work '{}' isn't valid (try 16h or 2d).", row.work.trim()))?;
                if let Some(k) = p.tasks[i].assignments.iter().position(|a| a.res == row.res) { p.set_assignment_work(i, k, w); }
            }
            let mode = if st.manual { TaskMode::Manual } else { TaskMode::Auto };
            if mode == TaskMode::Manual && p.tasks[i].mode != TaskMode::Manual { p.tasks[i].manual_start = Some(p.tasks[i].start); }
            p.tasks[i].mode = mode;
            let (o_dur, o_start, o_finish, o_pct, o_as, o_af, _, _) = &st.orig;
            let new_dur = if st.dur.trim() != o_dur.trim() { Some(p.parse_dur(&st.dur).ok_or("The duration isn't valid (try 3d, 2w or 4h).")?) } else { None };
            if st.milestone != p.tasks[i].is_milestone() {
                if st.milestone { p.set_duration(i, new_dur.unwrap_or(0)); p.tasks[i].milestone = true; }
                else if p.tasks[i].duration == 0 { p.set_duration(i, new_dur.filter(|&d| d > 0).unwrap_or(p.minutes_per_day)); }
                else { p.tasks[i].milestone = false; if let Some(d) = new_dur { p.set_duration(i, d); } }
            } else if let Some(d) = new_dur { p.set_duration(i, d); }
            if st.start.trim() != o_start.trim() { let dt = cal.day_start(parse_date(&st.start).ok_or("The start date isn't valid.")?); p.set_start(i, dt); p.tasks[i].start = dt; }
            if st.finish.trim() != o_finish.trim() && !st.milestone {
                let w = cal.work_between(p.tasks[i].start, cal.day_end(parse_date(&st.finish).ok_or("The finish date isn't valid.")?));
                if w < 0 { return Err("The finish can't be before the start.".into()); } p.set_duration(i, w);
            }
            if st.pct != *o_pct { p.schedule(); p.set_percent(i, st.pct); }
            if st.actual_start.trim() != o_as.trim() {
                let v = read_dt(&st.actual_start, &cal, false, "actual start")?; p.set_actual_start(i, v);
                if v.is_some() && p.tasks[i].percent == 0 { p.tasks[i].percent = 1.max(st.pct); }
            }
            if st.actual_finish.trim() != o_af.trim() {
                let v = read_dt(&st.actual_finish, &cal, true, "actual finish")?;
                if let (Some(f), Some(s)) = (v, p.tasks[i].actual_start) { if f < s { return Err("The actual finish can't be before the actual start.".into()); } }
                p.set_actual_finish(i, v);
            }
        }
        self.checkpoint(); self.proj = p; self.changed(); Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::easy::tests::{test_app, two_at_once};

    #[test]
    fn milestone_box_keeps_a_typed_duration() {
        let mut p = two_at_once(); p.set_duration(0, 0);
        let mut app = test_app(p); let mpd = app.proj.minutes_per_day;
        let mut st = TaskInfoState::from_task(&app.proj, 0);
        (st.milestone, st.dur) = (false, "3d".into());
        app.apply_task_info(&st).unwrap();
        assert_eq!(app.proj.tasks[0].duration, 3 * mpd); assert!(!app.proj.tasks[0].is_milestone());
        app.proj.set_duration(0, 0);
        let mut st = TaskInfoState::from_task(&app.proj, 0);
        st.milestone = false; app.apply_task_info(&st).unwrap();
        assert_eq!(app.proj.tasks[0].duration, mpd);
    }
}
