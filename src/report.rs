//! A status report anyone can read: where the plan stands, what happened since an earlier
//! version, what's coming up and what needs attention. Written as plain text or as an A4 PDF.

use crate::diff::{compare, shift_words, work_days, Comparison, TaskChangeKind};
use crate::forecast::Forecast;
use crate::model::*;
use crate::pdf::{self, Color, Doc, Weight};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Health { OnTrack, AtRisk, Behind, Done }

impl Health {
    pub fn label(self) -> &'static str {
        match self { Self::OnTrack => "On track", Self::AtRisk => "At risk", Self::Behind => "Behind", Self::Done => "Done" }
    }
}

/// A row in a list of the report (a task and a short note).
#[derive(Clone, Debug)]
pub struct Line { pub task: String, pub note: String }
impl Line { fn new(t: impl AsRef<str>, n: impl AsRef<str>) -> Self { Self { task: t.as_ref().into(), note: n.as_ref().into() } } }

/// A bar of the timeline: a phase (top-level task) or a milestone.
#[derive(Clone, Debug)]
pub struct Bar {
    pub name: String, pub start: NaiveDateTime, pub finish: NaiveDateTime,
    pub percent: u8, pub milestone: bool, pub late: bool,
}

impl Bar {
    fn from_task(t: &Task, milestone: bool, today: NaiveDate) -> Self {
        Self {
            name: t.name.clone(), start: t.start, finish: t.finish, percent: t.percent,
            milestone, late: t.percent < 100 && finish_day(t.start, t.finish) < today,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Report {
    pub project: String, pub manager: String, pub today: NaiveDate, pub health: Health,
    pub percent: f64, pub done: usize, pub total: usize, pub finish: NaiveDateTime,
    pub finish_vs: Option<(f64, String)>, pub summary: Vec<String>, pub since: Option<String>,
    pub completed: Vec<Line>, pub slipped: Vec<Line>, pub added: Vec<Line>,
    pub upcoming: Vec<Line>, pub attention: Vec<Line>, pub attention_total: usize,
    pub forecast: Option<String>, pub bars: Vec<Bar>,
}

fn day(d: NaiveDateTime) -> String { d.format("%a %-d %b").to_string() }
/// The day a task finishes on. A finish at midnight ends the day before, unless it's a moment.
pub fn finish_day(start: NaiveDateTime, finish: NaiveDateTime) -> NaiveDate {
    if finish > start { (finish - Duration::minutes(1)).date() } else { finish.date() }
}
fn finish_text(t: &Task) -> String { finish_day(t.start, t.finish).format("%a %-d %b").to_string() }

impl Report {
    /// Build the report for `p` on `today`. `since` is an earlier version and label; `fc` a forecast.
    pub fn build(p: &Project, since: Option<(&Project, String)>, today: NaiveDate, fc: Option<&Forecast>) -> Report {
        let mut p = p.clone();
        p.schedule();
        let leaves: Vec<&Task> = p.tasks.iter().filter(|t| !t.summary).collect();
        let (wsum, wdone) = leaves.iter().fold((0.0, 0.0), |(s, d), t| {
            let w = (t.duration as f64).max(60.0);
            (s + w, d + w * t.percent as f64 / 100.0)
        });
        let percent = if wsum > 0.0 { wdone / wsum * 100.0 } else { 0.0 };
        let done = leaves.iter().filter(|t| t.percent >= 100).count();
        let finish = if p.tasks.is_empty() { p.start_moment() } else { p.finish_date() };
        let now = today.and_hms_opt(0, 0, 0).unwrap_or_default();
        let base_finish = p.tasks.iter().filter_map(|t| t.baseline.map(|b| b.1)).max();
        let cmp: Option<(Comparison, String)> = since.as_ref().map(|(old, label)| {
            let mut o = (*old).clone(); o.schedule();
            (compare(&o, &p), label.clone())
        });
        let finish_vs = match (base_finish, &cmp) {
            (Some(b), _) => Some((work_days(&p, b, finish), "the baseline".into())),
            (None, Some((c, label))) if c.finish_before.is_some() => Some((c.finish_shift, label.clone())),
            _ => None,
        };
        let overdue: Vec<&Task> = leaves.iter().copied().filter(|t| t.percent < 100 && finish_day(t.start, t.finish) < today).collect();
        // an overdue task is listed once, as overdue, even when it is past its deadline too
        let missed: Vec<&Task> = leaves.iter().copied()
            .filter(|t| t.deadline_missed() && t.percent < 100 && finish_day(t.start, t.finish) >= today).collect();
        let late_by = finish_vs.as_ref().map_or(0.0, |x| x.0);
        let health = if !leaves.is_empty() && done == leaves.len() { Health::Done }
        else if late_by >= 5.0 || overdue.iter().any(|t| t.critical) { Health::Behind }
        else if late_by >= 0.5 || !overdue.is_empty() || !missed.is_empty() || fc.is_some_and(|f| f.chance_on_plan() < 0.5) { Health::AtRisk }
        else { Health::OnTrack };

        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let mut attention: Vec<Line> = overdue.iter().map(|t| {
            let days = (today - finish_day(t.start, t.finish)).num_days();
            Line::new(&t.name, format!(
                "should have finished {} ({days} day{} ago){}",
                finish_text(t), if days == 1 { "" } else { "s" }, if t.critical { ", holds up the finish" } else { "" },
            ))
        }).collect();
        attention.extend(missed.iter().map(|t| Line::new(&t.name, format!(
            "finishes {} but the deadline is {}", finish_text(t), t.deadline.map(day).unwrap_or_default(),
        ))));
        attention.extend(p.resources.iter()
            .filter(|r| r.overallocated && leaves.iter().any(|t| t.percent < 100 && t.has_resource(r.uid)))
            .map(|r| Line::new(&r.name, "has more work than time at some point")));
        let attention_total = attention.len();
        if attention.len() > 12 {
            let more = attention.len() - 11;
            attention.truncate(11);
            attention.push(Line::new(format!("and {more} more"), ""));
        }

        let horizon = today + Duration::days(14);
        let mut upcoming: Vec<(NaiveDateTime, Line)> = leaves.iter().copied()
            .filter(|t| t.percent < 100 && finish_day(t.start, t.finish) >= today && t.start.date() <= horizon)
            .map(|t| {
                let note = if t.start <= now { format!("due {}", finish_text(t)) }
                else if t.is_milestone() { format!("milestone {}", day(t.start)) }
                else { format!("starts {}, due {}", day(t.start), finish_text(t)) };
                let people = p.resource_names(t);
                (t.finish, Line::new(&t.name, if people.is_empty() { note } else { format!("{note} · {people}") }))
            }).collect();
        upcoming.sort_by_key(|x| x.0);
        let upcoming: Vec<Line> = upcoming.into_iter().map(|x| x.1).take(10).collect();

        let (mut completed, mut slipped, mut added) = (vec![], vec![], vec![]);
        if let Some((c, _)) = &cmp {
            completed.extend(c.completed.iter().filter_map(|&uid| p.index_of_uid(uid))
                .map(|i| Line::new(&p.tasks[i].name, p.resource_names(&p.tasks[i]))));
            let mut moved: Vec<_> = c.tasks.iter()
                .filter(|x| !x.summary && x.finish_shift >= 0.5 && matches!(x.kind, TaskChangeKind::Changed(_))).collect();
            moved.sort_by(|a, b| b.finish_shift.partial_cmp(&a.finish_shift).unwrap_or(std::cmp::Ordering::Equal));
            for x in moved.into_iter().take(6) {
                let why = match &x.kind {
                    TaskChangeKind::Changed(f) => f.iter().find(|f| matches!(f.field, crate::diff::Field::Duration))
                        .map(|f| format!(" (now {}, was {})", f.after, f.before)).unwrap_or_default(),
                    _ => String::new(),
                };
                slipped.push(Line::new(&x.name, format!("finishes {}{why}", shift_words(x.finish_shift))));
            }
            added.extend(c.tasks.iter().filter(|x| x.kind == TaskChangeKind::Added && !x.summary).take(6).map(|x| Line::new(&x.name, "")));
        }

        let mut s = format!("{percent:.0}% done, {done} of {} task{} complete. Expected to finish {}",
            leaves.len(), plural(leaves.len()), day(finish));
        if let Some((d, vs)) = &finish_vs {
            if d.abs() >= 0.05 { s.push_str(&format!(", {} than {vs}", shift_words(*d))); }
            else { s.push_str(&format!(", the same as {vs}")); }
        }
        s.push('.');
        let mut summary = vec![s];
        if let Some((c, label)) = &cmp {
            let mut parts = vec![];
            if !c.completed.is_empty() { parts.push(format!("{} task{} finished", c.completed.len(), plural(c.completed.len()))); }
            if !c.started.is_empty() { parts.push(format!("{} started", c.started.len())); }
            if !added.is_empty() { parts.push(format!("{} added", added.len())); }
            if parts.is_empty() { parts.push("no tasks were finished".into()); }
            summary.push(format!("Since {label}: {}.", parts.join(", ")));
        }
        if !attention.is_empty() {
            summary.push(format!("{attention_total} thing{} need{} attention.",
                plural(attention_total), if attention_total == 1 { "s" } else { "" }));
        }
        let forecast = fc.map(|f| format!(
            "Forecast: {} to finish by the planned {}; 80% sure by {}, 95% by {}.",
            crate::forecast::odds_words(f.chance_on_plan()), day(f.planned), day(f.percentile(80.0)), day(f.percentile(95.0)),
        ));

        let min_level = p.tasks.iter().map(|t| t.level).min().unwrap_or(1);
        let top = (min_level..min_level + 3)
            .find(|&l| p.tasks.iter().filter(|t| t.level == l && !t.is_milestone()).count() > 1).unwrap_or(min_level);
        let mut bars: Vec<Bar> = p.tasks.iter().filter(|t| t.level == top && !t.is_milestone())
            .take(14).map(|t| Bar::from_task(t, false, today)).collect();
        bars.extend(p.tasks.iter().filter(|t| t.is_milestone() && t.level <= top + 1)
            .take(8).map(|t| Bar::from_task(t, true, today)));

        Report {
            project: if p.name.trim().is_empty() { "Project".into() } else { p.name.clone() },
            manager: p.manager.clone(), today, health, percent, done, total: leaves.len(),
            finish, finish_vs, summary, since: cmp.map(|c| c.1),
            completed, slipped, added, upcoming, attention, attention_total, forecast, bars,
        }
    }

    fn sections(&self, upcoming_title: &str) -> [(String, &[Line], Color); 5] {
        let since = self.since.as_deref().unwrap_or("");
        [
            (format!("Done since {since}"), &self.completed, GREEN),
            (format!("Later than {since}"), &self.slipped, AMBER),
            (format!("New since {since}"), &self.added, BLUE),
            ("Needs attention".into(), &self.attention, RED),
            (upcoming_title.into(), &self.upcoming, BLUE),
        ]
    }

    /// The report as plain text, for an email or a chat message.
    pub fn text(&self) -> String {
        let mut s = format!("{} — status {}\nStatus: {}\n\n", self.project, self.today.format("%-d %b %Y"), self.health.label());
        for l in &self.summary { s.push_str(l); s.push('\n'); }
        if let Some(f) = &self.forecast { s.push_str(f); s.push('\n'); }
        for (title, lines, _) in self.sections("Coming up (next 2 weeks)") {
            if lines.is_empty() { continue; }
            s.push_str(&format!("\n{title}\n"));
            for l in lines {
                if l.note.is_empty() { s.push_str(&format!("• {}\n", l.task)); }
                else { s.push_str(&format!("• {} — {}\n", l.task, l.note)); }
            }
        }
        s
    }

    /// The report as a PDF (A4).
    pub fn pdf(&self) -> Vec<u8> {
        let mut w = Writer::new(&format!("{} — status report", self.project));
        w.ensure(70.0);
        let page = w.doc.current();
        page.text(MARGIN, w.y + 22.0, 22.0, Weight::Bold, INK, &pdf::ellipsize(&self.project, 22.0, Weight::Bold, CONTENT_W - 110.0));
        let mut sub = format!("Status report · {}", self.today.format("%A %-d %B %Y"));
        if !self.manager.trim().is_empty() { sub.push_str(&format!(" · {}", self.manager.trim())); }
        page.text(MARGIN, w.y + 42.0, 10.5, Weight::Regular, INK2, &sub);
        let (fill, fg) = health_colors(self.health);
        let lw = pdf::text_width(self.health.label(), 11.0, Weight::Bold) + 24.0;
        page.round_rect(MARGIN + CONTENT_W - lw, w.y + 6.0, lw, 24.0, 12.0, fill);
        page.text(MARGIN + CONTENT_W - lw + 12.0, w.y + 22.0, 11.0, Weight::Bold, fg, self.health.label());
        w.y += 60.0;
        let vs_note = self.finish_vs.as_ref().map(|(d, vs)| {
            if d.abs() < 0.05 { format!("as in {vs}") } else { format!("{} vs {vs}", shift_words(*d)) }
        }).unwrap_or_default();
        let cards = [
            ("Complete", format!("{:.0}%", self.percent), String::new()),
            ("Finish", day(self.finish), vs_note),
            ("Tasks done", format!("{} of {}", self.done, self.total), String::new()),
            ("Needs attention", self.attention_total.to_string(), String::new()),
        ];
        let (cw, page) = ((CONTENT_W - 30.0) / 4.0, w.doc.current());
        for (k, (cap, val, note)) in cards.iter().enumerate() {
            let x = MARGIN + k as f32 * (cw + 10.0);
            page.round_rect(x, w.y, cw, 62.0, 8.0, CARD_BG);
            page.text(x + 12.0, w.y + 18.0, 9.0, Weight::Regular, INK3, cap);
            page.text(x + 12.0, w.y + 38.0, 15.0, Weight::Bold, INK, &pdf::ellipsize(val, 15.0, Weight::Bold, cw - 20.0));
            if !note.is_empty() {
                let c = if note.contains("later") { LATE_NOTE } else { INK3 };
                page.text(x + 12.0, w.y + 53.0, 8.5, Weight::Regular, c, &pdf::ellipsize(note, 8.5, Weight::Regular, cw - 20.0));
            }
        }
        w.y += 80.0;
        for l in &self.summary { w.para(l, 11.0, Weight::Regular, INK); }
        if let Some(f) = &self.forecast { w.para(f, 11.0, Weight::Regular, INK); }
        w.y += 6.0;
        if !self.bars.is_empty() { w.timeline(&self.bars, self.today); }
        for (title, lines, dot) in self.sections("Coming up in the next 2 weeks") { w.list(&title, lines, dot); }
        w.finish()
    }
}

const INK: Color = Color(24, 28, 36); const INK2: Color = Color(80, 88, 102); const INK3: Color = Color(130, 137, 150);
const LINE_COL: Color = Color(226, 229, 235); const ROW_LINE: Color = Color(232, 234, 239); const CARD_BG: Color = Color(246, 247, 250);
const BLUE: Color = Color(47, 102, 235); const BLUE_SOFT: Color = Color(205, 218, 250);
const RED: Color = Color(210, 60, 60); const RED_SOFT: Color = Color(246, 205, 200);
const GREEN: Color = Color(22, 150, 90); const AMBER: Color = Color(205, 130, 20);
const LATE_NOTE: Color = Color(190, 60, 50); const DIAMOND: Color = Color(35, 40, 52);
const PAGE_W: f32 = 595.0; const PAGE_H: f32 = 842.0; const MARGIN: f32 = 44.0;
const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN;

fn health_colors(h: Health) -> (Color, Color) {
    match h {
        Health::OnTrack | Health::Done => (Color(222, 245, 232), Color(20, 120, 70)),
        Health::AtRisk => (Color(253, 240, 214), Color(150, 95, 10)),
        Health::Behind => (Color(253, 226, 224), Color(170, 45, 40)),
    }
}

/// Lays content out down the page, starting new pages as needed.
struct Writer { doc: Doc, y: f32 }

impl Writer {
    fn new(title: &str) -> Writer {
        let mut doc = Doc::new(PAGE_W, PAGE_H); doc.set_title(title); doc.page();
        Writer { doc, y: MARGIN }
    }
    fn ensure(&mut self, h: f32) { if self.y + h > PAGE_H - MARGIN { self.doc.page(); self.y = MARGIN; } }
    fn para(&mut self, s: &str, size: f32, wt: Weight, c: Color) {
        for l in pdf::wrap(s, size, wt, CONTENT_W) {
            self.ensure(size * 1.5); self.y += size * 1.45;
            self.doc.current().text(MARGIN, self.y, size, wt, c, &l);
        }
        self.y += size * 0.5;
    }
    fn list(&mut self, title: &str, lines: &[Line], dot: Color) {
        if lines.is_empty() { return; }
        self.ensure(50.0); self.y += 18.0;
        self.doc.current().text(MARGIN, self.y, 12.5, Weight::Bold, INK, title);
        self.y += 6.0;
        let name_w = CONTENT_W * 0.42;
        for l in lines {
            let note = pdf::wrap(&l.note, 9.5, Weight::Regular, CONTENT_W - name_w - 18.0);
            let h = 18.0f32.max(note.len() as f32 * 13.0 + 5.0);
            self.ensure(h);
            let page = self.doc.current();
            page.line(MARGIN, self.y + 0.5, MARGIN + CONTENT_W, self.y + 0.5, 0.5, ROW_LINE);
            page.round_rect(MARGIN + 1.0, self.y + 7.5, 5.0, 5.0, 2.5, dot);
            page.text(MARGIN + 14.0, self.y + 13.5, 10.0, Weight::Bold, INK, &pdf::ellipsize(&l.task, 10.0, Weight::Bold, name_w - 18.0));
            for (k, n) in note.iter().enumerate() {
                page.text(MARGIN + name_w + 4.0, self.y + 13.5 + k as f32 * 13.0, 9.5, Weight::Regular, INK2, n);
            }
            self.y += h;
        }
    }
    fn timeline(&mut self, bars: &[Bar], today: NaiveDate) {
        let row = 17.0;
        self.ensure(64.0 + bars.len() as f32 * row);
        self.y += 14.0;
        self.doc.current().text(MARGIN, self.y, 12.5, Weight::Bold, INK, "Timeline");
        self.y += 10.0;
        let lo = bars.iter().map(|b| b.start).min().unwrap_or_default().date();
        let hi = bars.iter().map(|b| b.finish).max().unwrap_or_default().date().max(lo + Duration::days(7));
        let (label_w, x0, xw) = (150.0, MARGIN + 150.0, CONTENT_W - 150.0);
        let span = (hi - lo).num_days().max(1) as f32 + 1.0;
        let xat = |d: NaiveDateTime| x0 + ((d - lo.and_hms_opt(0, 0, 0).unwrap_or_default()).num_minutes() as f32 / 1440.0) / span * xw;
        let (top, bot, page) = (self.y + 18.0, self.y + 18.0 + bars.len() as f32 * row, self.doc.current());
        let step = [1u32, 2, 3, 6, 12, 24, 60, 120, 600, 1200]
            .into_iter().find(|s| *s as f32 * (xw / span * 30.44) >= 24.0).unwrap_or(12_000);
        let label = if step >= 12 { "%Y" } else { "%b" };
        let mut m = NaiveDate::from_ymd_opt(lo.year(), if step >= 12 { 1 } else { lo.month() }, 1).unwrap_or(lo);
        let mut first = true;
        while m <= hi {
            if m >= lo {
                let x = xat(m.and_hms_opt(0, 0, 0).unwrap_or_default());
                page.line(x, top - 4.0, x, bot, 0.5, LINE_COL);
                page.text(x + 3.0, top - 6.0, 8.0, Weight::Regular, INK3, &m.format(label).to_string());
            } else if first {
                page.text(x0 + 2.0, top - 6.0, 8.0, Weight::Regular, INK3, &lo.format(label).to_string());
            }
            first = false;
            let Some(next) = m.checked_add_months(chrono::Months::new(step)) else { break };
            m = next;
        }
        for (k, b) in bars.iter().enumerate() {
            let y = top + k as f32 * row;
            page.text(MARGIN, y + 11.0, 9.0, if b.milestone { Weight::Regular } else { Weight::Bold },
                if b.milestone { INK2 } else { INK }, &pdf::ellipsize(&b.name, 9.0, Weight::Bold, label_w - 10.0));
            if b.milestone { page.diamond(xat(b.start), y + 8.0, 5.0, if b.late { RED } else { DIAMOND }); continue; }
            let (x1, x2) = (xat(b.start), xat(b.finish).max(xat(b.start) + 2.0));
            let (base, fill) = if b.late { (RED_SOFT, RED) } else { (BLUE_SOFT, BLUE) };
            page.round_rect(x1, y + 3.0, x2 - x1, 10.0, 3.0, base);
            let done = (x2 - x1) * b.percent as f32 / 100.0;
            if done > 0.5 { page.round_rect(x1, y + 3.0, done, 10.0, 3.0, fill); }
        }
        let tx = xat(today.and_hms_opt(12, 0, 0).unwrap_or_default());
        if tx >= x0 && tx <= x0 + xw {
            page.line(tx, top - 2.0, tx, bot, 1.0, RED);
            page.text(tx + 2.0, bot + 9.0, 7.5, Weight::Bold, RED, "Today");
        }
        self.y = bot + 14.0;
    }
    fn finish(self) -> Vec<u8> { self.doc.finish() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_task_is_listed_once_and_on_the_right_day() {
        let mut p = crate::chart::round_the_clock(&[("Pour", 2)]);
        let tue = NaiveDate::from_ymd_opt(2026, 1, 6).unwrap();
        assert_eq!(finish_day(p.tasks[0].start, p.tasks[0].finish), tue);
        let r = Report::build(&p, None, tue, None); assert_eq!(r.attention_total, 0, "{:?}", r.attention);
        p.tasks[0].deadline = Some(tue.and_hms_opt(0, 0, 0).unwrap());
        let r = Report::build(&p, None, tue + Duration::days(1), None);
        assert_eq!(r.attention_total, 1, "{:?}", r.attention);
        assert!(r.attention[0].note.contains("Tue 6 Jan"), "{:?}", r.attention);
        let m = tue.and_hms_opt(0, 0, 0).unwrap();
        assert_eq!(finish_day(m, m), tue);
    }

    #[test]
    fn report_tells_what_happened_since_an_earlier_version() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 16).unwrap();
        let mut old = Project::sample(today); old.schedule();
        let mut now = old.clone();
        let open = (0..now.tasks.len()).find(|&i| !now.tasks[i].summary && now.tasks[i].percent < 100).unwrap();
        now.set_percent(open, 100);
        let slip = (0..now.tasks.len()).rev()
            .find(|&i| !now.tasks[i].summary && now.tasks[i].percent < 100 && now.tasks[i].duration > 0).unwrap();
        let d = now.tasks[slip].duration * 2;
        now.set_duration(slip, d); now.schedule();
        let r = Report::build(&now, Some((&old, "last week".into())), today, None);
        assert!(r.completed.iter().any(|l| l.task == now.tasks[open].name));
        assert!(r.slipped.iter().any(|l| l.task == now.tasks[slip].name), "{:?}", r.slipped);
        let text = r.text();
        assert!(text.contains("Done since last week"), "{text}");
        assert!(text.contains("Status: "));
        let pdf = r.pdf();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.len() > 1000);
    }
}
