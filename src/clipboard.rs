//! Copying tasks out of the plan and pasting tasks in.
//!
//! Copied tasks go on the clipboard as tab-separated rows with a header, which spreadsheets
//! (Excel, Numbers, Google Sheets) paste as a table. PlanDeck also keeps the tasks themselves,
//! so pasting them back keeps everything: links between them, people with their units and work,
//! notes, constraints. Text from anywhere else is read as a table when it has tabs (the header
//! row says which column is which) or as a list otherwise: one task per line, indented lines
//! become subtasks, and bullets, numbers and checkboxes are understood.

use crate::model::*;
use chrono::NaiveDate;
use std::collections::HashMap;
use std::ops::Range;

/// Tasks copied in PlanDeck, with what's needed to paste them into this or another plan.
#[derive(Clone, Debug)]
pub struct Clip {
    /// What was put on the system clipboard.
    pub text: String,
    /// The copied tasks, with outline levels starting at 1.
    pub tasks: Vec<Task>,
    /// People assigned to them, as in the plan they came from.
    pub resources: Vec<Resource>,
    /// Names of the task calendars they use, by uid in the plan they came from.
    pub calendars: Vec<(u32, String)>,
    pub custom_fields: Vec<CustomField>,
}

impl Clip {
    /// Whether the clipboard still holds what was copied here (so the tasks can be pasted in full).
    pub fn matches(&self, text: &str) -> bool {
        same_text(&self.text, text)
    }
}

fn same_text(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace("\r\n", "\n").trim_end().to_string();
    norm(a) == norm(b)
}

/// The rows copying `sel` takes: each selected task with the tasks inside it, in plan order.
pub fn copied_rows(p: &Project, sel: &[usize]) -> Vec<usize> {
    let mut sorted: Vec<usize> = sel.iter().copied().filter(|&r| r < p.tasks.len()).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut rows = vec![];
    let mut until = 0;
    for r in sorted {
        if r < until {
            continue;
        }
        until = p.subtree_end(r);
        rows.extend(r..until);
    }
    rows
}

/// Levels starting at 1 with no jumps of more than one level, keeping the shape of `levels`.
fn relative_levels(levels: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(levels.len());
    // (level in the source, level in the result) of the open parents
    let mut stack: Vec<(u32, u32)> = vec![];
    for &l in levels {
        while stack.last().is_some_and(|&(src, _)| src >= l) {
            stack.pop();
        }
        let lvl = stack.last().map(|&(_, r)| r + 1).unwrap_or(1);
        stack.push((l, lvl));
        out.push(lvl);
    }
    out
}

/// A spreadsheet cell: quoted when it holds a tab, a line break or a quote.
fn cell(s: &str) -> String {
    if s.contains(['\t', '\n', '\r', '"']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Copy the selected tasks (and the tasks inside them).
pub fn copy_rows(p: &Project, sel: &[usize]) -> Clip {
    let rows = copied_rows(p, sel);
    let levels = relative_levels(&rows.iter().map(|&r| p.tasks[r].level).collect::<Vec<_>>());
    let tasks: Vec<Task> = rows
        .iter()
        .zip(&levels)
        .map(|(&r, &l)| {
            let mut t = p.tasks[r].clone();
            t.level = l;
            t
        })
        .collect();

    let mut resources: Vec<Resource> = vec![];
    for a in tasks.iter().flat_map(|t| &t.assignments) {
        if !resources.iter().any(|r| r.uid == a.res) {
            if let Some(r) = p.res_by_uid(a.res) {
                resources.push(r.clone());
            }
        }
    }
    let calendars = tasks
        .iter()
        .filter_map(|t| t.calendar)
        .filter_map(|u| p.calendar_by_uid(u).map(|c| (u, c.name.clone())))
        .collect();

    // The text: the columns people expect in a spreadsheet, plus deadlines, notes and custom
    // fields when some copied task has one. Names are indented two spaces a level, like CSV export.
    let any = |f: &dyn Fn(&Task) -> bool| tasks.iter().any(f);
    let deadlines = any(&|t| t.deadline.is_some());
    let notes = any(&|t| !t.notes.trim().is_empty());
    let customs: Vec<usize> = (0..p.custom_fields.len()).filter(|&k| any(&|t| t.custom.get(k).is_some_and(|v| !v.is_empty()))).collect();
    let mut head: Vec<String> = ["Task Name", "Duration", "Start", "Finish", "Resource Names", "% Complete"].map(String::from).to_vec();
    if deadlines {
        head.push("Deadline".into());
    }
    if notes {
        head.push("Notes".into());
    }
    head.extend(customs.iter().map(|&k| p.custom_fields[k].name.clone()));
    let mut text = head.iter().map(|h| cell(h)).collect::<Vec<_>>().join("\t");
    for (k, &r) in rows.iter().enumerate() {
        let t = &p.tasks[r];
        let mut cells = vec![
            format!("{}{}", "  ".repeat(levels[k] as usize - 1), t.name),
            p.fmt_dur(t.duration),
            t.start.format("%Y-%m-%d").to_string(),
            t.finish.format("%Y-%m-%d").to_string(),
            p.resource_names(t),
            format!("{}%", t.percent),
        ];
        if deadlines {
            cells.push(t.deadline.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default());
        }
        if notes {
            cells.push(t.notes.clone());
        }
        cells.extend(customs.iter().map(|&c| p.custom_value(r, c).to_string()));
        text.push('\n');
        text.push_str(&cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join("\t"));
    }
    text.push('\n');

    Clip { text, tasks, resources, calendars, custom_fields: p.custom_fields.clone() }
}

/// Paste copied tasks at row `at`, the first ones at outline level `level`. People and
/// calendars are matched by name (people the plan doesn't have yet are added); links to tasks
/// that weren't copied are left out. Returns the rows of the new tasks.
pub fn paste_clip(p: &mut Project, at: usize, level: u32, clip: &Clip) -> Range<usize> {
    let at = at.min(p.tasks.len());
    let uids: HashMap<u32, u32> = clip.tasks.iter().map(|t| (t.uid, p.alloc_uid())).collect();
    let mut people: HashMap<u32, u32> = HashMap::new();
    for r in &clip.resources {
        let uid = match p.resources.iter().find(|x| x.name.eq_ignore_ascii_case(&r.name)) {
            Some(x) => x.uid,
            None => {
                let uid = p.alloc_res_uid();
                p.resources.push(Resource { uid, calendar: None, overallocated: false, ..r.clone() });
                p.ensure_resource_calendar(uid);
                uid
            }
        };
        people.insert(r.uid, uid);
    }
    let fields: Vec<Option<usize>> = clip
        .custom_fields
        .iter()
        .map(|f| p.custom_fields.iter().position(|g| g.name.eq_ignore_ascii_case(&f.name) && g.numeric == f.numeric))
        .collect();
    let tasks: Vec<Task> = clip
        .tasks
        .iter()
        .map(|t| {
            let mut custom: Vec<String> = vec![];
            for (k, v) in t.custom.iter().enumerate() {
                if let Some(&Some(j)) = fields.get(k) {
                    if custom.len() <= j {
                        custom.resize(j + 1, String::new());
                    }
                    custom[j] = v.clone();
                }
            }
            let calendar = t
                .calendar
                .and_then(|u| clip.calendars.iter().find(|c| c.0 == u))
                .and_then(|(_, name)| p.calendars.iter().find(|c| &c.name == name))
                .map(|c| c.uid);
            Task {
                uid: uids[&t.uid],
                level: t.level - 1 + level.max(1),
                preds: t.preds.iter().filter_map(|l| uids.get(&l.pred).map(|&pred| Link { pred, ..l.clone() })).collect(),
                assignments: t
                    .assignments
                    .iter()
                    .filter_map(|a| people.get(&a.res).map(|&res| Assignment { res, ..a.clone() }))
                    .collect(),
                calendar,
                custom,
                // new tasks aren't part of the plan's baseline
                baseline: None,
                ..t.clone()
            }
        })
        .collect();
    let n = tasks.len();
    p.tasks.splice(at..at, tasks);
    at..at + n
}

// ---------------------------------------------------------------------------
// Text from other apps
// ---------------------------------------------------------------------------

/// A task read from pasted text.
#[derive(Debug, Default, PartialEq, Clone)]
pub struct PastedTask {
    /// Outline level, 1 = the level it's pasted at.
    pub level: u32,
    pub name: String,
    pub duration: Option<i64>,
    pub start: Option<NaiveDate>,
    pub finish: Option<NaiveDate>,
    pub deadline: Option<NaiveDate>,
    pub people: Option<String>,
    pub percent: Option<u8>,
    pub notes: Option<String>,
    /// Values of the plan's custom fields, by field index.
    pub custom: Vec<(usize, String)>,
}

/// What was read from pasted text.
#[derive(Debug, Default, PartialEq)]
pub struct Pasted {
    pub tasks: Vec<PastedTask>,
    /// It was a list, so each line can be a sentence like "Bake cake 2 days @Sam".
    pub sentences: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Name,
    Duration,
    Start,
    Finish,
    Deadline,
    People,
    Percent,
    Notes,
    /// "Outline Level": 1, 2, 3 …
    Level,
    /// "WBS" or "Outline Number": 1.2.3 (its depth is the outline level)
    Wbs,
    Custom(usize),
    /// A column we know but don't read (ID, predecessors, cost …).
    Ignore,
}

fn header_field(p: &Project, h: &str) -> Option<Field> {
    let h = h.trim().trim_end_matches(':').trim().to_lowercase();
    if let Some(k) = p.custom_fields.iter().position(|f| f.name.to_lowercase() == h) {
        return Some(Field::Custom(k));
    }
    Some(match h.as_str() {
        "task name" | "name" | "task" | "tasks" | "title" | "activity" | "item" | "to do" | "to-do" | "todo" | "what" | "summary" => Field::Name,
        "duration" | "length" | "days" | "estimate" | "how long" => Field::Duration,
        "start" | "start date" | "starts" | "begin" | "begins" | "from" => Field::Start,
        "finish" | "finish date" | "end" | "end date" | "ends" | "due" | "due date" | "to" => Field::Finish,
        "deadline" => Field::Deadline,
        "resource names" | "resources" | "people" | "person" | "assigned to" | "assignee" | "assignees" | "owner" | "owners" | "who" => Field::People,
        "% complete" | "percent complete" | "% done" | "progress" | "complete" | "done" => Field::Percent,
        "notes" | "note" | "description" | "details" | "comments" => Field::Notes,
        "outline level" | "level" => Field::Level,
        "wbs" | "outline number" => Field::Wbs,
        "id" | "unique id" | "#" | "predecessors" | "comes after" | "successors" | "work" | "cost" | "mode" | "total slack" | "wiggle room" | "baseline start" | "baseline finish" | "status" => Field::Ignore,
        _ => return None,
    })
}

/// Split tab-separated text into rows of cells, reading quoted cells the way spreadsheets write
/// them (a quoted cell can hold tabs, line breaks and doubled quotes).
fn split_tsv(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row: Vec<String> = vec![];
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    let mut at_cell_start = true;
    while let Some(c) = chars.next() {
        match c {
            '"' if at_cell_start => {
                // a quoted cell, up to the quote that isn't doubled
                while let Some(c) = chars.next() {
                    if c == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                            cur.push('"');
                        } else {
                            break;
                        }
                    } else {
                        cur.push(c);
                    }
                }
                at_cell_start = false;
            }
            '\t' => {
                row.push(std::mem::take(&mut cur));
                at_cell_start = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut cur));
                rows.push(std::mem::take(&mut row));
                at_cell_start = true;
            }
            _ => {
                cur.push(c);
                at_cell_start = false;
            }
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(cur);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    rows
}

/// Width of the indentation at the start of a line (a tab counts as four spaces).
fn indent_width(s: &str) -> usize {
    s.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// Outline levels (from 1) for lines indented by these widths.
fn levels_from_indents(widths: &[usize]) -> Vec<u32> {
    let mut stack: Vec<usize> = vec![];
    widths
        .iter()
        .map(|&w| {
            while stack.last().is_some_and(|&top| top > w) {
                stack.pop();
            }
            if stack.last().is_none_or(|&top| top < w) {
                stack.push(w);
            }
            stack.len() as u32
        })
        .collect()
}

fn parse_percent(s: &str) -> Option<u8> {
    let s = s.trim();
    match s.to_lowercase().as_str() {
        "done" | "yes" | "y" | "x" | "true" | "✓" | "✔" | "complete" | "completed" => return Some(100),
        "no" | "n" | "false" | "" => return Some(0),
        _ => {}
    }
    let v: f64 = s.trim_end_matches('%').trim().replace(',', ".").parse().ok()?;
    (0.0..=100.0).contains(&v).then(|| v.round() as u8)
}

/// Read pasted text as tasks: a table when it has tabs, a list otherwise.
pub fn parse_pasted(p: &Project, text: &str) -> Pasted {
    // a tab after a line's indentation separates cells; tabs before it only indent
    let table = text.lines().any(|l| l.trim_start().trim_end().contains('\t'));
    let mut out = if table { parse_table(p, text) } else { parse_list(text) };
    let levels = relative_levels(&out.tasks.iter().map(|t| t.level).collect::<Vec<_>>());
    for (t, l) in out.tasks.iter_mut().zip(levels) {
        t.level = l;
    }
    out
}

fn parse_table(p: &Project, text: &str) -> Pasted {
    let rows = split_tsv(text);
    let Some(first) = rows.first() else { return Pasted::default() };
    let fields: Vec<Option<Field>> = first.iter().map(|h| header_field(p, h)).collect();
    let known = fields.iter().filter(|f| f.is_some()).count();
    let has_header = fields.contains(&Some(Field::Name)) || known >= 2;
    let (fields, body) = if has_header {
        // the name is the named column, or else the first column we don't know
        let mut fields = fields;
        if !fields.contains(&Some(Field::Name)) {
            if let Some(f) = fields.iter_mut().find(|f| f.is_none()) {
                *f = Some(Field::Name);
            }
        }
        (fields, &rows[1..])
    } else {
        (vec![Some(Field::Name)], &rows[..])
    };

    let mut tasks = vec![];
    let mut widths = vec![];
    let mut explicit_levels = vec![];
    for row in body {
        let mut t = PastedTask::default();
        let mut level = None;
        let mut width = 0;
        for (k, raw) in row.iter().enumerate() {
            let v = raw.trim();
            let field = match fields.get(k) {
                Some(f) => *f,
                // no header: guess the other columns from their values
                None if !has_header && !v.is_empty() => {
                    if v.ends_with('%') {
                        Some(Field::Percent)
                    } else if parse_date(v).is_some() {
                        Some(if t.start.is_none() { Field::Start } else { Field::Finish })
                    } else if t.duration.is_none() && p.parse_dur(v).is_some() {
                        Some(Field::Duration)
                    } else {
                        None
                    }
                }
                None => None,
            };
            match field {
                Some(Field::Name) => {
                    width = indent_width(raw);
                    t.name = v.to_string();
                }
                Some(Field::Duration) => t.duration = p.parse_dur(v).filter(|d| *d >= 0),
                Some(Field::Start) => t.start = parse_date(v),
                Some(Field::Finish) => t.finish = parse_date(v),
                Some(Field::Deadline) => t.deadline = parse_date(v),
                Some(Field::People) if !v.is_empty() => t.people = Some(v.to_string()),
                Some(Field::Percent) if !v.is_empty() => t.percent = parse_percent(v),
                Some(Field::Notes) if !v.is_empty() => t.notes = Some(raw.trim_end().to_string()),
                Some(Field::Level) => level = v.parse::<u32>().ok().filter(|l| *l >= 1),
                Some(Field::Wbs) if !v.is_empty() => level = Some(v.split('.').filter(|s| !s.is_empty()).count() as u32),
                Some(Field::Custom(c)) if !v.is_empty() => {
                    let numeric = p.custom_fields[c].numeric;
                    let value = if numeric {
                        v.trim_end_matches('%').trim().replace(',', ".").parse::<f64>().ok().map(fmt_custom_number)
                    } else {
                        Some(v.to_string())
                    };
                    if let Some(value) = value {
                        t.custom.push((c, value));
                    }
                }
                _ => {}
            }
        }
        if t.name.is_empty() {
            continue;
        }
        widths.push(width);
        explicit_levels.push(level);
        tasks.push(t);
    }
    // outline from an "Outline Level" or "WBS" column when there is one, else from indented names
    let from_indent = levels_from_indents(&widths);
    let use_explicit = explicit_levels.iter().any(|l| l.is_some());
    for (k, t) in tasks.iter_mut().enumerate() {
        t.level = if use_explicit { explicit_levels[k].unwrap_or(1) } else { from_indent[k] };
    }
    Pasted { tasks, sentences: false }
}

/// "- ", "* ", "• ", "1. ", "2) " … at the start of a list line.
fn strip_bullet(s: &str) -> &str {
    for b in ["- ", "* ", "+ ", "• ", "◦ ", "▪ ", "‣ ", "– ", "— "] {
        if let Some(rest) = s.strip_prefix(b) {
            return rest.trim_start();
        }
    }
    // numbers: "1. ", "12) ", "1.2. "
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let num = &s[..end];
    if num.starts_with(|c: char| c.is_ascii_digit()) {
        let rest = &s[end..];
        if num.ends_with('.') && rest.starts_with(char::is_whitespace) {
            return rest.trim_start();
        }
        if !num.contains('.') {
            if let Some(rest) = rest.strip_prefix(')') {
                if rest.starts_with(char::is_whitespace) {
                    return rest.trim_start();
                }
            }
        }
    }
    s
}

fn parse_list(text: &str) -> Pasted {
    let mut tasks = vec![];
    // Markdown headings ("# Phase", "## Step") open a level; the lines under one go inside it.
    let mut heading = 0u32;
    // (number of #s, level) of the headings the current line is under
    let mut headings: Vec<(usize, u32)> = vec![];
    let mut widths: Vec<usize> = vec![];
    let mut pending: Vec<PastedTask> = vec![];
    let flush = |pending: &mut Vec<PastedTask>, widths: &mut Vec<usize>, heading: u32, tasks: &mut Vec<PastedTask>| {
        for (mut t, l) in pending.drain(..).zip(levels_from_indents(widths)) {
            t.level = heading + l;
            tasks.push(t);
        }
        widths.clear();
    };
    for line in text.lines() {
        let body = line.trim();
        if body.is_empty() {
            continue;
        }
        let hashes = body.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && body[hashes..].starts_with(' ') {
            flush(&mut pending, &mut widths, heading, &mut tasks);
            let name = body[hashes..].trim().to_string();
            if name.is_empty() {
                continue;
            }
            // a heading goes inside the closest heading above it with fewer #s
            while headings.last().is_some_and(|&(h, _)| h >= hashes) {
                headings.pop();
            }
            let level = headings.last().map(|&(_, l)| l + 1).unwrap_or(1);
            headings.push((hashes, level));
            tasks.push(PastedTask { level, name, ..Default::default() });
            heading = level;
            continue;
        }
        // rules and other lines without a word ("---", "***")
        if !body.chars().any(char::is_alphanumeric) {
            continue;
        }
        let mut name = strip_bullet(body);
        let mut percent = None;
        for (box_, pct) in [("[ ]", 0u8), ("[x]", 100), ("[X]", 100), ("☐", 0), ("☑", 100), ("✅", 100)] {
            if let Some(rest) = name.strip_prefix(box_) {
                name = rest.trim_start();
                percent = Some(pct);
                break;
            }
        }
        if name.is_empty() {
            continue;
        }
        widths.push(indent_width(line));
        pending.push(PastedTask { name: name.to_string(), percent, ..Default::default() });
    }
    flush(&mut pending, &mut widths, heading, &mut tasks);
    Pasted { tasks, sentences: true }
}

/// Add the tasks read from pasted text at row `at`, the first ones at outline level `level`.
/// Lines of a list are read as sentences too ("Bake cake 2 days after Buy flour @Sam").
/// Returns the rows of the new tasks.
pub fn paste_tasks(p: &mut Project, at: usize, level: u32, pasted: &Pasted, today: NaiveDate) -> Range<usize> {
    let at = at.min(p.tasks.len());
    let n = pasted.tasks.len();
    for (k, pt) in pasted.tasks.iter().enumerate() {
        let uid = p.alloc_uid();
        let mut t = Task::new(uid, &pt.name, p.minutes_per_day);
        t.level = pt.level - 1 + level.max(1);
        p.tasks.insert(at + k, t);
    }
    for (k, pt) in pasted.tasks.iter().enumerate() {
        let r = at + k;
        // a task with tasks inside gets its dates from them
        let parent = pasted.tasks.get(k + 1).is_some_and(|next| next.level > pt.level);
        let cal = p.task_calendar(&p.tasks[r]);
        if !parent {
            if let Some(d) = pt.duration {
                p.set_duration(r, d);
            } else if let (Some(s), Some(f)) = (pt.start, pt.finish) {
                p.set_duration(r, cal.work_between(cal.day_start(s), cal.day_end(f)).max(0));
            }
            if let Some(s) = pt.start {
                p.set_start(r, cal.day_start(s));
            }
        }
        if let Some(d) = pt.deadline {
            p.tasks[r].deadline = Some(cal.day_end(d));
        }
        if let Some(people) = &pt.people {
            p.set_resource_names(r, people);
        }
        if let Some(notes) = &pt.notes {
            p.tasks[r].notes = notes.clone();
        }
        for (c, v) in &pt.custom {
            p.set_custom_value(r, *c, v.clone());
        }
        if pasted.sentences && !parent {
            let q = crate::easy::parse_quick_add(p, &pt.name, today, Some(r));
            if q.understood_anything() && !q.name.is_empty() {
                p.tasks[r].name = q.name.clone();
                crate::easy::apply_quick_add(p, r, &q, today);
            }
        }
    }
    // progress needs the dates, which need the outline and links in place
    p.normalize_levels();
    p.schedule();
    for (k, pt) in pasted.tasks.iter().enumerate() {
        if let Some(pct) = pt.percent.filter(|&v| v > 0) {
            p.set_percent(at + k, pct);
        }
    }
    at..at + n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn today() -> NaiveDate {
        d(2026, 12, 7)
    }

    fn names(p: &Project) -> Vec<(u32, &str)> {
        p.tasks.iter().map(|t| (t.level, t.name.as_str())).collect()
    }

    fn blank() -> Project {
        let mut p = Project::new_blank(today());
        p.schedule();
        p
    }

    #[test]
    fn copying_takes_subtasks_and_keeps_links_and_people_when_pasted_back() {
        let mut p = Project::sample(today());
        let parent = (0..p.tasks.len()).find(|&i| p.tasks[i].summary).unwrap();
        let end = p.subtree_end(parent);
        let inner_links = (parent..end).filter(|&i| p.tasks[i].preds.iter().any(|l| p.index_of_uid(l.pred).is_some_and(|j| (parent..end).contains(&j)))).count();
        assert!(inner_links > 0, "the sample's first phase has links inside it");
        let clip = copy_rows(&p, &[parent]);
        assert_eq!(clip.tasks.len(), end - parent);
        assert_eq!(clip.tasks[0].level, 1);
        assert!(clip.text.starts_with("Task Name\tDuration\tStart\tFinish\tResource Names\t% Complete"));
        assert_eq!(clip.text.lines().count(), end - parent + 1);

        let before = p.tasks.len();
        let rows = paste_clip(&mut p, before, 1, &clip);
        p.normalize_levels();
        p.schedule();
        assert_eq!(p.tasks.len(), before + (end - parent));
        for (k, r) in rows.clone().enumerate() {
            let (a, b) = (&p.tasks[parent + k], &p.tasks[r]);
            assert_eq!(a.name, b.name);
            assert_eq!(a.duration, b.duration);
            assert_eq!(a.level, b.level);
            assert_ne!(a.uid, b.uid);
            assert_eq!(p.resource_names(a), p.resource_names(b));
        }
        // links between copied tasks point at the copies
        let pasted_links = rows.clone().filter(|&i| p.tasks[i].preds.iter().any(|l| p.index_of_uid(l.pred).is_some_and(|j| rows.contains(&j)))).count();
        assert_eq!(pasted_links, inner_links);
        assert!(rows.clone().all(|i| p.tasks[i].preds.iter().all(|l| rows.contains(&p.index_of_uid(l.pred).unwrap()))));
    }

    #[test]
    fn pasting_into_another_plan_adds_the_people() {
        let src = Project::sample(today());
        let i = (0..src.tasks.len()).find(|&i| !src.tasks[i].assignments.is_empty() && !src.tasks[i].summary).unwrap();
        let clip = copy_rows(&src, &[i]);
        let mut p = blank();
        paste_clip(&mut p, 0, 1, &clip);
        p.schedule();
        assert_eq!(p.resource_names(&p.tasks[0]), src.resource_names(&src.tasks[i]));
        assert!(p.tasks[0].preds.is_empty());
        assert!(p.tasks[0].baseline.is_none());
    }

    #[test]
    fn clipboard_text_from_here_is_recognized() {
        let p = Project::sample(today());
        let clip = copy_rows(&p, &[1]);
        assert!(clip.matches(&clip.text.replace('\n', "\r\n")));
        assert!(!clip.matches("Something else"));
    }

    #[test]
    fn a_plain_list_with_indents_and_bullets() {
        let text = "Plan the party\n  - Pick a date\n  - Invite friends\n    1. Write the list\n    2) Send invitations\n\n---\nClean up\n";
        let mut p = blank();
        let pasted = parse_pasted(&p, text);
        assert!(pasted.sentences);
        paste_tasks(&mut p, 0, 1, &pasted, today());
        assert_eq!(
            names(&p),
            vec![(1, "Plan the party"), (2, "Pick a date"), (2, "Invite friends"), (3, "Write the list"), (3, "Send invitations"), (1, "Clean up")]
        );
        assert!(p.tasks[0].summary && p.tasks[2].summary);
        assert_eq!(p.tasks[1].duration, p.minutes_per_day);
    }

    #[test]
    fn list_lines_are_read_as_sentences() {
        let mut p = blank();
        let pasted = parse_pasted(&p, "Buy flour\nBake cake 2 days after Buy flour @Sam\nBuy 2 days of food");
        paste_tasks(&mut p, 0, 1, &pasted, today());
        assert_eq!(p.tasks[1].name, "Bake cake");
        assert_eq!(p.tasks[1].duration, 2 * p.minutes_per_day);
        assert_eq!(p.tasks[1].preds.len(), 1);
        assert_eq!(p.tasks[1].preds[0].pred, p.tasks[0].uid);
        assert_eq!(p.resource_names(&p.tasks[1]), "Sam");
        assert_eq!(p.tasks[2].name, "Buy 2 days of food");
    }

    #[test]
    fn markdown_headings_and_checkboxes() {
        let text = "# Launch\n## Design\n- [x] Sketch\n- [ ] Review\n## Build\n- Code\n# Afterwards\nParty";
        let mut p = blank();
        let pasted = parse_pasted(&p, text);
        paste_tasks(&mut p, 0, 1, &pasted, today());
        assert_eq!(
            names(&p),
            vec![(1, "Launch"), (2, "Design"), (3, "Sketch"), (3, "Review"), (2, "Build"), (3, "Code"), (1, "Afterwards"), (2, "Party")]
        );
        assert_eq!(p.tasks[2].percent, 100);
        assert_eq!(p.tasks[3].percent, 0);
    }

    #[test]
    fn a_spreadsheet_with_a_header() {
        let text = "Task\tOwner\tStart\tEnd\tProgress\tNotes\n\
                    Design\tAda\t2026-12-14\t2026-12-18\t50%\t\"Two lines,\nwith a \"\"quote\"\"\"\n\
                    Build\tAda, Linus\t12/21/2026\t12/23/2026\t\t\n";
        let mut p = blank();
        let pasted = parse_pasted(&p, text);
        assert!(!pasted.sentences);
        assert_eq!(pasted.tasks.len(), 2);
        assert_eq!(pasted.tasks[0].notes.as_deref(), Some("Two lines,\nwith a \"quote\""));
        paste_tasks(&mut p, 0, 1, &pasted, today());
        p.schedule();
        let (a, b) = (&p.tasks[0], &p.tasks[1]);
        assert_eq!(a.start.date(), d(2026, 12, 14));
        assert_eq!(a.finish.date(), d(2026, 12, 18));
        assert_eq!(a.duration, 5 * p.minutes_per_day);
        assert_eq!(a.percent, 50);
        assert_eq!(p.resource_names(a), "Ada");
        assert_eq!(p.resource_names(b), "Ada, Linus");
        assert_eq!(b.start.date(), d(2026, 12, 21));
        assert_eq!(b.duration, 3 * p.minutes_per_day);
        assert_eq!(p.resources.len(), 2);
    }

    #[test]
    fn a_table_without_a_header_is_guessed() {
        let p = blank();
        let pasted = parse_pasted(&p, "Design\t3d\t2026-12-14\nBuild\t2 weeks\t\t40%\n");
        assert_eq!(pasted.tasks.len(), 2);
        assert_eq!(pasted.tasks[0].duration, Some(3 * p.minutes_per_day));
        assert_eq!(pasted.tasks[0].start, Some(d(2026, 12, 14)));
        assert_eq!(pasted.tasks[1].duration, Some(p.minutes_per_week * 2));
        assert_eq!(pasted.tasks[1].percent, Some(40));
    }

    #[test]
    fn outline_from_wbs_or_indented_names() {
        let p = blank();
        let wbs = parse_pasted(&p, "WBS\tName\n1\tA\n1.1\tB\n1.1.1\tC\n2\tD\n");
        assert_eq!(wbs.tasks.iter().map(|t| t.level).collect::<Vec<_>>(), vec![1, 2, 3, 1]);
        let indented = parse_pasted(&p, "Task Name\tDuration\nA\t1d\n  B\t2d\n    C\t3d\nD\t1d\n");
        assert_eq!(indented.tasks.iter().map(|t| t.level).collect::<Vec<_>>(), vec![1, 2, 3, 1]);
    }

    #[test]
    fn copied_text_reads_back_the_same() {
        let p = Project::sample(today());
        let all: Vec<usize> = (0..p.tasks.len()).collect();
        let clip = copy_rows(&p, &all);
        let pasted = parse_pasted(&p, &clip.text);
        assert_eq!(pasted.tasks.len(), p.tasks.len());
        for (t, pt) in p.tasks.iter().zip(&pasted.tasks) {
            assert_eq!(t.name, pt.name);
            assert_eq!(t.level, pt.level);
            assert_eq!(Some(t.duration), pt.duration);
            assert_eq!(Some(t.start.date()), pt.start);
        }
    }

    #[test]
    fn levels_start_at_the_paste_level_without_jumps() {
        assert_eq!(relative_levels(&[3, 4, 4, 3, 2, 5]), vec![1, 2, 2, 1, 1, 2]);
        assert_eq!(levels_from_indents(&[0, 4, 2, 0]), vec![1, 2, 2, 1]);
    }
}
