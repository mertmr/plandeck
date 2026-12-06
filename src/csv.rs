//! Reading task lists from spreadsheets (CSV or TSV), such as a plan kept in Excel, Numbers
//! or Google Sheets, or a CSV exported by PlanDeck itself.
//!
//! Columns are found by their headings, so they may be in any order and use the usual names
//! ("Task Name" or "Name", "Predecessors" or "Depends on", and so on). An outline level, WBS
//! number or indentation in the task name gives the hierarchy. Columns PlanDeck doesn't know
//! are kept as custom fields, so a budget column survives the import.

use crate::model::*;
use chrono::{Local, NaiveDate};
use std::collections::HashMap;

pub fn read_csv(src: &str, fallback_name: &str) -> Result<Project, String> {
    read_csv_at(src, fallback_name, Local::now().date_naive())
}

pub fn read_csv_at(src: &str, fallback_name: &str, today: NaiveDate) -> Result<Project, String> {
    let src = src.trim_start_matches('\u{feff}');
    let delimiter = detect_delimiter(src);
    let rows = parse_rows(src, delimiter);
    let (header_line, header) = rows
        .iter()
        .find(|(_, row)| row.iter().any(|c| !c.trim().is_empty()))
        .ok_or("The spreadsheet is empty.")?;
    if header.iter().all(|c| c.trim().is_empty()) {
        return Err("The spreadsheet has no column headings.".into());
    }
    let (cols, used) = Columns::read(header);
    let name_col = cols
        .name
        .ok_or("The spreadsheet needs a task-name column (for example \"Task Name\", \"Name\" or \"Task\").")?;
    let body: Vec<(usize, Vec<String>)> = rows
        .iter()
        .skip_while(|(l, _)| l != header_line)
        .skip(1)
        .cloned()
        .collect();
    let custom_cols = custom_columns(header, &used, &body, name_col);

    // Read the rows first, so the project can start on the earliest date the sheet mentions.
    let mut records = vec![];
    for (line, row) in &body {
        if row.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let raw_name = cell(row, Some(name_col));
        let name = raw_name.trim();
        if name.is_empty() {
            continue;
        }
        let level = task_level(row, &cols, raw_name);
        let duration = match cell(row, cols.duration).trim() {
            "" => None,
            text => Some(
                parse_duration_in(text, DAY_MIN, WEEK_MIN, 20).ok_or_else(|| {
                    format!("Line {line} (\"{name}\"): can't read the duration \"{text}\".")
                })?,
            ),
        };
        let start = parse_date_cell(row, cols.start, *line, name, "start date")?;
        let finish = parse_date_cell(row, cols.finish, *line, name, "finish date")?;
        let deadline = parse_date_cell(row, cols.deadline, *line, name, "deadline")?;
        let id = cell(row, cols.id).trim().parse::<u32>().ok();
        let custom = custom_cols
            .iter()
            .map(|c| custom_value(cell(row, Some(c.column)), c.numeric))
            .collect();
        records.push(Record {
            line: *line,
            name: name.to_string(),
            level,
            duration,
            start,
            finish,
            deadline,
            preds: cell(row, cols.pred).trim().to_string(),
            resources: cell(row, cols.resources).trim().to_string(),
            percent: parse_percent(cell(row, cols.percent)),
            milestone: parse_yes(cell(row, cols.milestone)),
            notes: cell(row, cols.notes).trim().to_string(),
            custom,
            id,
        });
    }
    if records.is_empty() {
        return Err(format!(
            "The spreadsheet has headings but no tasks (the task names are in the \"{}\" column).",
            header[name_col].trim()
        ));
    }

    let project_date = records
        .iter()
        .filter_map(|r| r.start.map(|(d, _)| d))
        .min()
        .unwrap_or(today);
    let mut p = Project::new_blank(project_date);
    p.name = if fallback_name.trim().is_empty() {
        "Imported plan".into()
    } else {
        fallback_name.trim().into()
    };
    p.source = "CSV spreadsheet".into();
    let cal = p.calendar();
    let default_time = p.start_moment().time();
    let at_end = |d: NaiveDate| cal.prev_end(d.and_hms_opt(23, 59, 0).unwrap());

    for c in &custom_cols {
        p.custom_fields.push(CustomField {
            name: c.name.clone(),
            field: c.field.clone(),
            field_id: task_field_id(&c.field)
                .map(|f| 0x0B40_0000 + f as u32)
                .unwrap_or(0),
            numeric: c.numeric,
        });
    }

    let mut file_starts = HashMap::new();
    for rec in &records {
        let start = rec
            .start
            .map(|(d, t)| d.and_time(t.unwrap_or(default_time)));
        let finish = rec.finish.map(|(d, t)| match t {
            Some(t) => d.and_time(t),
            None => at_end(d),
        });
        let duration = match rec.duration {
            Some(d) => d,
            None => match (start, finish) {
                (Some(a), Some(b)) if b > a => cal.work_between(a, b).max(0),
                _ => p.minutes_per_day,
            },
        };
        let uid = p.alloc_uid();
        let mut t = Task::new(uid, &rec.name, duration);
        t.level = rec.level;
        t.percent = rec.percent;
        t.milestone = rec.milestone || duration == 0;
        t.notes = rec.notes.clone();
        t.deadline = rec.deadline.map(|(d, time)| match time {
            Some(time) => d.and_time(time),
            None => at_end(d),
        });
        if let Some(a) = start {
            file_starts.insert(uid, a);
            // Progress has dates too: keep them as the task's actuals so a partly finished
            // task doesn't move when the rest of the sheet is rescheduled.
            if rec.percent > 0 {
                t.actual_start = Some(a);
                if rec.percent >= 100 {
                    t.actual_finish = finish;
                }
            }
        }
        if !rec.custom.is_empty() {
            t.custom = rec.custom.clone();
        }
        p.tasks.push(t);
    }

    // Predecessors name the task IDs in the sheet: its ID column when there is one, otherwise
    // the row numbers.
    let explicit: Vec<Option<u32>> = records.iter().map(|r| r.id).collect();
    let unique = explicit
        .iter()
        .flatten()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    let use_ids = explicit.iter().all(Option::is_some) && unique.len() == records.len();
    let id_to_row: HashMap<u32, usize> = records
        .iter()
        .enumerate()
        .map(|(i, r)| {
            (
                if use_ids {
                    r.id.unwrap_or(i as u32 + 1)
                } else {
                    i as u32 + 1
                },
                i,
            )
        })
        .collect();
    for (i, rec) in records.iter().enumerate() {
        if rec.preds.is_empty() {
            continue;
        }
        let links = parse_links(&rec.preds, &id_to_row, &p)
            .map_err(|e| format!("Line {} (\"{}\"): {e}", rec.line, rec.name))?;
        for (pred_row, kind, lag) in links {
            if pred_row == i {
                return Err(format!(
                    "Line {} (\"{}\"): a task can't come after itself.",
                    rec.line, rec.name
                ));
            }
            let pred_uid = p.tasks[pred_row].uid;
            let succ_uid = p.tasks[i].uid;
            if p.creates_cycle(pred_uid, succ_uid) {
                return Err(format!(
                    "Line {} (\"{}\"): coming after \"{}\" would make a loop.",
                    rec.line, rec.name, p.tasks[pred_row].name
                ));
            }
            p.tasks[i].preds.push(Link {
                pred: pred_uid,
                kind,
                lag,
            });
        }
    }
    for (i, rec) in records.iter().enumerate() {
        if !rec.resources.is_empty() {
            p.set_resource_names(i, &rec.resources);
        }
    }

    p.normalize_levels();
    p.after_load();
    // Dates that a later neighbour would otherwise pull earlier keep their day through a
    // start-no-earlier-than constraint, as they do when Microsoft Project opens a file.
    p.keep_file_starts(&file_starts);
    Ok(p)
}

struct Record {
    line: usize,
    name: String,
    level: u32,
    duration: Option<i64>,
    start: Option<(NaiveDate, Option<chrono::NaiveTime>)>,
    finish: Option<(NaiveDate, Option<chrono::NaiveTime>)>,
    deadline: Option<(NaiveDate, Option<chrono::NaiveTime>)>,
    preds: String,
    resources: String,
    percent: u8,
    milestone: bool,
    notes: String,
    custom: Vec<String>,
    id: Option<u32>,
}

#[derive(Default)]
struct Columns {
    name: Option<usize>,
    level: Option<usize>,
    wbs: Option<usize>,
    duration: Option<usize>,
    start: Option<usize>,
    finish: Option<usize>,
    deadline: Option<usize>,
    pred: Option<usize>,
    resources: Option<usize>,
    percent: Option<usize>,
    milestone: Option<usize>,
    notes: Option<usize>,
    id: Option<usize>,
}

impl Columns {
    fn read(header: &[String]) -> (Columns, Vec<bool>) {
        let mut used = vec![false; header.len()];
        let mut find = |names: &[&str]| -> Option<usize> {
            for (i, h) in header.iter().enumerate() {
                if !used[i] && names.iter().any(|n| canon(h) == canon(n)) {
                    used[i] = true;
                    return Some(i);
                }
            }
            None
        };
        let cols = Columns {
            name: find(&[
                "Task Name",
                "Name",
                "Task",
                "Activity",
                "Item",
                "Task Title",
            ]),
            level: find(&["Outline Level", "Level"]),
            wbs: find(&["WBS", "Outline Number", "Outline"]),
            duration: find(&["Duration", "Length", "Estimate"]),
            start: find(&["Start", "Start Date", "Begin", "Begin Date"]),
            finish: find(&["Finish", "Finish Date", "End", "End Date"]),
            deadline: find(&["Deadline", "Deadline Date", "Due Date", "Due"]),
            pred: find(&[
                "Predecessors",
                "Predecessor",
                "Depends On",
                "Dependencies",
                "Blocked By",
                "After",
            ]),
            resources: find(&[
                "Resource Names",
                "Resources",
                "Resource",
                "Assigned To",
                "People",
                "Who",
                "Owner",
                "Assignee",
            ]),
            percent: find(&[
                "% Complete",
                "Percent Complete",
                "Complete",
                "Progress",
                "% Done",
                "Done",
            ]),
            milestone: find(&["Milestone", "Is Milestone"]),
            notes: find(&["Notes", "Note", "Description", "Comments", "Comment"]),
            id: find(&["ID", "Task ID", "TaskID"]),
        };
        // These are output by PlanDeck but calculated, so they don't need to be imported.
        let _ = find(&["Cost", "Total Cost"]);
        (cols, used)
    }
}

struct CustomColumn {
    column: usize,
    name: String,
    field: String,
    numeric: bool,
}

/// Columns PlanDeck doesn't know become custom fields, keeping the values in the plan.
fn custom_columns(
    header: &[String],
    used: &[bool],
    body: &[(usize, Vec<String>)],
    name_col: usize,
) -> Vec<CustomColumn> {
    let mut out = vec![];
    let mut next_text = 1u32;
    let mut next_number = 1u32;
    let tasks: Vec<&Vec<String>> = body
        .iter()
        .map(|(_, row)| row)
        .filter(|row| !cell(row, Some(name_col)).trim().is_empty())
        .collect();
    for (i, h) in header.iter().enumerate() {
        if used.get(i).copied().unwrap_or(false) || h.trim().is_empty() {
            continue;
        }
        // A blank column in the sheet doesn't need to become an empty custom field.
        if !tasks
            .iter()
            .any(|row| !cell(row, Some(i)).trim().is_empty())
        {
            continue;
        }
        let name = h.trim().to_string();
        // A file written by PlanDeck may already name its custom fields Text2, Number1, and so on.
        let (field, numeric) = match field_name(&name) {
            Some((field, numeric)) => {
                if numeric {
                    next_number = next_number.max(field_number(&field).map(|n| n + 1).unwrap_or(1));
                } else {
                    next_text = next_text.max(field_number(&field).map(|n| n + 1).unwrap_or(1));
                }
                (field, numeric)
            }
            None => {
                let numeric = values_are_numbers(&tasks, i);
                if numeric {
                    let field = format!("Number{next_number}");
                    next_number += 1;
                    (field, true)
                } else {
                    let field = format!("Text{next_text}");
                    next_text += 1;
                    (field, false)
                }
            }
        };
        out.push(CustomColumn {
            column: i,
            name,
            field,
            numeric,
        });
    }
    out
}

fn field_name(header: &str) -> Option<(String, bool)> {
    let k = canon(header);
    for (prefix, numeric) in [("text", false), ("number", true)] {
        if let Some(number) = k.strip_prefix(prefix).and_then(|s| s.parse::<u32>().ok()) {
            if (1..=400).contains(&number) {
                let field = if numeric {
                    format!("Number{number}")
                } else {
                    format!("Text{number}")
                };
                return Some((field, numeric));
            }
        }
    }
    None
}

fn field_number(field: &str) -> Option<u32> {
    field
        .trim_start_matches(|c: char| c.is_ascii_alphabetic())
        .parse()
        .ok()
}

fn values_are_numbers(rows: &[&Vec<String>], column: usize) -> bool {
    let mut any = false;
    for row in rows {
        let v = cell(row, Some(column)).trim();
        if v.is_empty() {
            continue;
        }
        any = true;
        if parse_number(v).is_none() {
            return false;
        }
    }
    any
}

fn custom_value(v: &str, numeric: bool) -> String {
    let v = v.trim();
    if numeric {
        parse_number(v)
            .map(fmt_custom_number)
            .unwrap_or_else(|| v.to_string())
    } else {
        v.to_string()
    }
}

fn parse_number(v: &str) -> Option<f64> {
    let s = v.trim().trim_end_matches('%').trim().replace(',', "");
    s.parse::<f64>().ok()
}

fn cell(row: &[String], col: Option<usize>) -> &str {
    col.and_then(|i| row.get(i))
        .map(String::as_str)
        .unwrap_or("")
}

fn task_level(row: &[String], cols: &Columns, raw_name: &str) -> u32 {
    if let Some(n) = cell(row, cols.level)
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| *n >= 1)
    {
        return n;
    }
    let wbs = cell(row, cols.wbs).trim();
    if !wbs.is_empty() {
        let depth = wbs
            .split(['.', '/'])
            .filter(|s| !s.trim().is_empty())
            .count();
        if depth > 0 {
            return depth as u32;
        }
    }
    // PlanDeck's own CSV export writes two spaces of indentation per outline level.
    let indent: usize = raw_name
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 2 } else { 1 })
        .sum();
    if indent >= 2 {
        (indent / 2 + 1) as u32
    } else {
        1
    }
}

fn parse_date_cell(
    row: &[String],
    col: Option<usize>,
    line: usize,
    name: &str,
    what: &str,
) -> Result<Option<(NaiveDate, Option<chrono::NaiveTime>)>, String> {
    let text = cell(row, col).trim();
    if text.is_empty() {
        return Ok(None);
    }
    parse_datetime(text)
        .map(Some)
        .ok_or_else(|| format!("Line {line} (\"{name}\"): can't read the {what} \"{text}\"."))
}

fn parse_percent(text: &str) -> u8 {
    let t = text.trim();
    if t.eq_ignore_ascii_case("yes")
        || t.eq_ignore_ascii_case("done")
        || t.eq_ignore_ascii_case("true")
    {
        return 100;
    }
    if t.eq_ignore_ascii_case("no") || t.eq_ignore_ascii_case("false") {
        return 0;
    }
    let pct = t.ends_with('%');
    let v = t.trim_end_matches('%').trim().replace(',', ".");
    let Ok(n) = v.parse::<f64>() else { return 0 };
    // Spreadsheets often write progress as a fraction: 0.6 means 60 %.
    let n = if !pct && n > 0.0 && n < 1.0 {
        n * 100.0
    } else {
        n
    };
    n.round().clamp(0.0, 100.0) as u8
}

fn parse_yes(text: &str) -> bool {
    matches!(
        text.trim().to_lowercase().as_str(),
        "yes" | "y" | "true" | "1" | "x" | "milestone"
    )
}

fn parse_links(
    text: &str,
    id_to_row: &HashMap<u32, usize>,
    p: &Project,
) -> Result<Vec<(usize, LinkType, i64)>, String> {
    let mut out = vec![];
    for part in text.split([',', ';']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        let id: u32 = digits
            .parse()
            .map_err(|_| format!("\"{part}\" isn't a valid predecessor."))?;
        let row = id_to_row
            .get(&id)
            .copied()
            .ok_or_else(|| format!("There is no task with ID {id}."))?;
        let rest = part[digits.len()..].trim().to_uppercase();
        let (kind, rest) = if let Some(r) = rest.strip_prefix("FS") {
            (LinkType::FS, r)
        } else if let Some(r) = rest.strip_prefix("SS") {
            (LinkType::SS, r)
        } else if let Some(r) = rest.strip_prefix("FF") {
            (LinkType::FF, r)
        } else if let Some(r) = rest.strip_prefix("SF") {
            (LinkType::SF, r)
        } else {
            (LinkType::FS, rest.as_str())
        };
        let rest = rest.trim();
        let lag = if rest.is_empty() {
            0
        } else {
            let neg = rest.starts_with('-');
            let d = p
                .parse_dur(rest.trim_start_matches(['+', '-']))
                .ok_or_else(|| format!("Can't read the lag \"{rest}\" in \"{part}\"."))?;
            if neg {
                -d
            } else {
                d
            }
        };
        out.push((row, kind, lag));
    }
    Ok(out)
}

fn canon(s: &str) -> String {
    s.trim()
        .trim_start_matches('\u{feff}')
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '%')
        .collect()
}

/// Pick comma, semicolon or tab by whichever separates the most of the heading row.
fn detect_delimiter(src: &str) -> char {
    let mut scores = [0usize; 3];
    let delimiters = [',', ';', '\t'];
    let mut quoted = false;
    for c in src.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if c == '\n' && !quoted {
            break;
        } else if !quoted {
            if let Some(i) = delimiters.iter().position(|d| *d == c) {
                scores[i] += 1;
            }
        }
    }
    let best = scores
        .iter()
        .enumerate()
        .max_by_key(|(_, n)| **n)
        .map(|(i, _)| i)
        .unwrap_or(0);
    if scores[best] == 0 {
        ','
    } else {
        delimiters[best]
    }
}

/// Split CSV text into rows and fields, keeping line numbers for error messages. Quoted
/// fields may hold commas, quotes (`""`) and newlines; spaces are kept so an indented task
/// name still shows its outline level.
fn parse_rows(src: &str, delimiter: char) -> Vec<(usize, Vec<String>)> {
    let mut rows = vec![];
    let mut row = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut line = 1usize;
    let mut row_line = 1usize;
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        quoted = false;
                    }
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    field.push('\n');
                    line += 1;
                }
                '\n' => {
                    field.push('\n');
                    line += 1;
                }
                _ => field.push(c),
            }
        } else {
            match c {
                '"' if field.trim().is_empty() => {
                    field.clear();
                    quoted = true;
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    rows.push((row_line, std::mem::take(&mut row)));
                    line += 1;
                    row_line = line;
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push((row_line, std::mem::take(&mut row)));
                    line += 1;
                    row_line = line;
                }
                c if c == delimiter => {
                    row.push(std::mem::take(&mut field));
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push((row_line, row));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xmlio::write_csv;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn reads_a_sheet_with_phases_and_dates() {
        let sheet = "ID,WBS,Task Name,Duration,Start,Finish,Predecessors,Resource Names,% Complete,Notes,Budget\n\
1,1,Launch,0 days,2026-03-02 08:00,2026-03-02 08:00,,,0,,\n\
2,1.1,Plan,2 days,2026-03-02 08:00,2026-03-03 17:00,,Alex,50,A good start,1200\n\
3,1.2,Do it,1 day,2026-03-04 08:00,2026-03-04 17:00,2,Alex[50%],0,,300\n";
        let p = read_csv_at(sheet, "Launch", d(2026, 3, 2)).unwrap();
        assert_eq!(p.tasks.len(), 3);
        assert_eq!(p.source, "CSV spreadsheet");
        assert!(p.tasks[0].summary);
        assert_eq!(p.tasks[1].level, 2);
        assert_eq!(p.tasks[1].duration, 2 * DAY_MIN);
        assert_eq!(p.tasks[1].percent, 50);
        assert_eq!(p.tasks[1].notes, "A good start");
        assert_eq!(p.tasks[2].preds.len(), 1);
        assert_eq!(p.tasks[2].preds[0].pred, p.tasks[1].uid);
        assert_eq!(p.resource_names(&p.tasks[1]), "Alex");
        assert_eq!(p.resource_names(&p.tasks[2]), "Alex[50%]");
        assert_eq!(p.custom_fields.len(), 1);
        assert_eq!(p.custom_fields[0].name, "Budget");
        assert!(p.custom_fields[0].numeric);
        assert_eq!(p.custom_value(1, 0), "1200");
    }

    #[test]
    fn reads_plan_decks_own_export_back() {
        let original = Project::sample(d(2026, 3, 2));
        let sheet = write_csv(&original);
        let p = read_csv_at(&sheet, "Round trip", d(2026, 3, 2)).unwrap();
        assert_eq!(p.tasks.len(), original.tasks.len());
        for (a, b) in original.tasks.iter().zip(&p.tasks) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.level, b.level, "{}", a.name);
            assert_eq!(a.percent, b.percent, "{}", a.name);
            assert_eq!(original.pred_text(a), p.pred_text(b), "{}", a.name);
            assert_eq!(
                original.resource_names(a),
                p.resource_names(b),
                "{}",
                a.name
            );
            if !a.summary {
                assert_eq!(a.duration, b.duration, "{}", a.name);
            }
        }
    }

    #[test]
    fn indentation_and_semicolons_work() {
        let sheet = "Task Name;Duration\nPhase;0 days\n  Child;1 day\n";
        let p = read_csv_at(sheet, "Indented", d(2026, 3, 2)).unwrap();
        assert_eq!(p.tasks[0].name, "Phase");
        assert_eq!(p.tasks[1].name, "Child");
        assert_eq!(p.tasks[1].level, 2);
        assert!(p.tasks[0].summary);
    }

    #[test]
    fn quoted_fields_and_tabs_work() {
        let sheet = "Task Name\tDuration\tNotes\n\"Say \"\"hi\"\", please\"\t2 days\t\"Line one\nLine two\"";
        let p = read_csv_at(sheet, "Quoted", d(2026, 3, 2)).unwrap();
        assert_eq!(p.tasks[0].name, "Say \"hi\", please");
        assert_eq!(p.tasks[0].notes, "Line one\nLine two");
        assert_eq!(p.tasks[0].duration, 2 * DAY_MIN);
    }

    #[test]
    fn predecessor_ids_come_from_the_id_column() {
        let sheet =
            "ID,Task Name,Duration,Predecessors\n10,First,1 day,\n20,Second,1 day,10FS+1 day\n";
        let p = read_csv_at(sheet, "IDs", d(2026, 3, 2)).unwrap();
        assert_eq!(p.tasks[1].preds.len(), 1);
        assert_eq!(p.tasks[1].preds[0].pred, p.tasks[0].uid);
        assert_eq!(p.tasks[1].preds[0].kind, LinkType::FS);
        assert_eq!(p.tasks[1].preds[0].lag, DAY_MIN);
    }

    #[test]
    fn unknown_columns_become_custom_fields() {
        let sheet =
            "Task Name,Duration,Category,Budget\nA,1 day,Marketing,100\nB,2 days,Design,200\n";
        let p = read_csv_at(sheet, "Custom", d(2026, 3, 2)).unwrap();
        assert_eq!(p.custom_fields.len(), 2);
        assert_eq!(p.custom_fields[0].name, "Category");
        assert!(!p.custom_fields[0].numeric);
        assert_eq!(p.custom_fields[1].name, "Budget");
        assert!(p.custom_fields[1].numeric);
        assert_eq!(p.custom_value(0, 0), "Marketing");
        assert_eq!(p.custom_value(1, 1), "200");
    }

    #[test]
    fn start_dates_later_than_the_project_start_are_kept() {
        let sheet = "Task Name,Duration,Start\nA,1 day,2026-03-02\nB,1 day,2026-03-10\n";
        let p = read_csv_at(sheet, "Dates", d(2026, 3, 2)).unwrap();
        assert_eq!(p.tasks[0].start.date(), d(2026, 3, 2));
        assert_eq!(p.tasks[1].start.date(), d(2026, 3, 10));
    }

    #[test]
    fn clear_errors_for_bad_sheets() {
        assert_eq!(
            read_csv_at("Duration\n1 day", "x", d(2026, 1, 1)).unwrap_err(),
            "The spreadsheet needs a task-name column (for example \"Task Name\", \"Name\" or \"Task\")."
        );
        assert!(
            read_csv_at("Task Name,Duration\nA,soon", "x", d(2026, 1, 1))
                .unwrap_err()
                .contains("can't read the duration \"soon\"")
        );
        assert!(read_csv_at(
            "Task Name,Duration,Predecessors\nA,1 day,9",
            "x",
            d(2026, 1, 1)
        )
        .unwrap_err()
        .contains("no task with ID 9"));
    }
}
