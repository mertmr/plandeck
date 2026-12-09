//! Reading a task list from a CSV or TSV file, the kind a spreadsheet exports.
//!
//! The columns are found by their names, so a file works whether it comes from PlanDeck's own
//! CSV export (ID, WBS, Task Name, Duration, Start, Finish, Predecessors, Resource Names,
//! % Complete, Cost) or from Excel, Numbers or Google Sheets with headings like "Task",
//! "Owner", "Due" or "Depends on". Columns that aren't recognized become custom columns, so
//! their values are kept and a plan saved as CSV can be opened again.
//!
//! The outline comes from the WBS numbers ("1.2" is a child of "1"), an Outline Level column,
//! or the indentation of the task names. Links, people, progress, notes, deadlines and
//! milestones are read; dates and the schedule are computed the way every other import does.

use crate::model::*;
use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime};

const NAME_KEYS: &[&str] = &["taskname", "name", "task", "title", "activity", "item"];
const DURATION_KEYS: &[&str] = &["duration", "days", "length", "estimate", "plannedduration", "effort"];
const START_KEYS: &[&str] = &["start", "startdate", "begin", "begindate", "earlieststart"];
const FINISH_KEYS: &[&str] = &["finish", "finishdate", "end", "enddate", "completedon"];
const PRED_KEYS: &[&str] = &["predecessors", "predecessor", "predecessorids", "depends", "dependson", "dependencies", "after", "blockedby", "prereq", "prereqs"];
const RESOURCE_KEYS: &[&str] = &["resourcenames", "resources", "resource", "assignedto", "assigned", "people", "assignee", "assignees", "owner", "owners", "team", "whodoesit"];
const PERCENT_KEYS: &[&str] = &["complete", "percentcomplete", "percentcompleted", "pctcomplete", "percentdone", "progress", "done"];
const NOTES_KEYS: &[&str] = &["notes", "note", "description", "comments", "comment", "details"];
const WBS_KEYS: &[&str] = &["wbs", "wbsid", "wbsnumber", "outlinenumber"];
const OUTLINE_KEYS: &[&str] = &["outlinelevel", "level", "indent", "indentation"];
const ID_KEYS: &[&str] = &["id", "taskid", "uid", "uniqueid", "row"];
const MILESTONE_KEYS: &[&str] = &["milestone", "ismilestone"];
const DEADLINE_KEYS: &[&str] = &["deadline", "due", "duedate", "dueon", "mustfinishby"];
/// Columns that are understood but not imported, so they don't become custom columns.
const IGNORED_KEYS: &[&str] = &["cost", "totalcost", "fixedcost", "status"];

/// A custom column whose name is also a heading PlanDeck reads ("Status", "Notes") is saved
/// with this suffix, so it opens again as a custom column; the suffix is taken off then.
pub const CUSTOM_SUFFIX: &str = " (custom)";

/// A text that a spreadsheet would run as a formula (it starts with '=', '+', '-', '@', a tab
/// or a carriage return) gets a leading `'`, which spreadsheets show as text. Numbers such as
/// "-5" are left as they are. A text that already starts with `'` before such a character
/// gets one more, so `unguard` gives back exactly what was written.
pub fn guard(s: &str) -> std::borrow::Cow<'_, str> {
    let risky = s.trim_start_matches('\'').starts_with(['=', '+', '-', '@', '\t', '\r']);
    if risky && !s.trim().parse::<f64>().is_ok_and(|v| v.is_finite()) {
        format!("'{s}").into()
    } else {
        s.into()
    }
}

/// Undo `guard`: take off the `'` put before a text a spreadsheet would run as a formula.
fn unguard(s: String) -> String {
    match s.strip_prefix('\'') {
        Some(rest) if rest.trim_start_matches('\'').starts_with(['=', '+', '-', '@', '\t', '\r']) => rest.to_string(),
        _ => s,
    }
}

/// Whether a column heading is one PlanDeck reads into a built-in field (or ignores).
pub fn is_known_heading(h: &str) -> bool {
    let n = normalize(h);
    [NAME_KEYS, DURATION_KEYS, START_KEYS, FINISH_KEYS, PRED_KEYS, RESOURCE_KEYS, PERCENT_KEYS, NOTES_KEYS, WBS_KEYS, OUTLINE_KEYS, ID_KEYS, MILESTONE_KEYS, DEADLINE_KEYS, IGNORED_KEYS]
        .iter()
        .any(|keys| keys.contains(&n.as_str()))
}

/// Read a CSV (or semicolon or tab separated) task list.
pub fn read_csv(text: &str, fallback_name: &str) -> Result<Project, String> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Err("This CSV file is empty.".into());
    }
    let delim = detect_delimiter(text);
    let mut rows = parse_records(text, delim)?;
    while rows.last().is_some_and(|r| r.iter().all(|f| f.trim().is_empty())) {
        rows.pop();
    }
    // Some spreadsheets put a title above the headings; look for the heading row near the top.
    let header_at = (0..rows.len().min(10))
        .find(|&i| find_col(&rows[i], NAME_KEYS).is_some())
        .ok_or_else(|| "This file doesn't look like a task list: no Task Name (or Name) column was found.".to_string())?;
    let header = &rows[header_at];
    let body = &rows[header_at + 1..];
    if body.is_empty() {
        return Err("This CSV has headings but no tasks.".into());
    }

    let col = |keys: &[&str]| find_col(header, keys);
    let name_c = col(NAME_KEYS).expect("checked above");
    let dur_c = col(DURATION_KEYS);
    let start_c = col(START_KEYS);
    let finish_c = col(FINISH_KEYS);
    let pred_c = col(PRED_KEYS);
    let res_c = col(RESOURCE_KEYS);
    let pct_c = col(PERCENT_KEYS);
    let notes_c = col(NOTES_KEYS);
    let wbs_c = col(WBS_KEYS);
    let outline_c = col(OUTLINE_KEYS);
    let id_c = col(ID_KEYS);
    let ms_c = col(MILESTONE_KEYS);
    let deadline_c = col(DEADLINE_KEYS);

    let today = Local::now().date_naive();
    let mut proj = Project::new_blank(today);
    proj.source = "CSV".into();
    proj.name = fallback_name.to_string();

    // Every column PlanDeck doesn't know becomes a custom column, so its values are kept.
    let mut known: Vec<usize> = [Some(name_c), dur_c, start_c, finish_c, pred_c, res_c, pct_c, notes_c, wbs_c, outline_c, id_c, ms_c, deadline_c]
        .into_iter()
        .flatten()
        .collect();
    for (i, h) in header.iter().enumerate() {
        if IGNORED_KEYS.contains(&normalize(h).as_str()) {
            known.push(i);
        }
    }
    let mut used_fields: Vec<u16> = vec![];
    let custom_cols: Vec<(usize, bool)> = (0..header.len())
        .filter(|i| !known.contains(i) && !header[*i].trim().is_empty())
        .filter_map(|c| {
            let values: Vec<&str> = body.iter().map(|r| cell(r, Some(c)).trim()).filter(|v| !v.is_empty()).collect();
            let numeric = !values.is_empty() && values.iter().all(|v| parse_number(v).is_some());
            let field = next_field(if numeric { "Number" } else { "Text" }, if numeric { 20 } else { 30 }, &used_fields)?;
            let id = task_field_id(&field)?;
            used_fields.push(id);
            let name = header[c].trim();
            proj.custom_fields.push(CustomField {
                name: name.strip_suffix(CUSTOM_SUFFIX).unwrap_or(name).to_string(),
                field,
                field_id: 0x0B40_0000 + id as u32,
                numeric,
            });
            Some((c, numeric))
        })
        .collect();

    // The smallest indentation tells how deep one level is drawn, for sheets that indent names.
    let indent_unit = body
        .iter()
        .map(|r| leading_spaces(cell(r, Some(name_c))))
        .filter(|n| *n > 0)
        .min()
        .unwrap_or(2)
        .max(1);

    struct Draft {
        name: String,
        level: u32,
        duration: i64,
        start: Option<NaiveDateTime>,
        finish: Option<NaiveDateTime>,
        percent: Option<u8>,
        notes: String,
        deadline: Option<NaiveDateTime>,
        milestone: bool,
        resources: String,
        preds: String,
        external_id: String,
        wbs: String,
        custom: Vec<String>,
    }

    let mut drafts: Vec<Draft> = Vec::new();
    let mut first_start: Option<NaiveDate> = None;
    for r in body {
        let raw_name = cell(r, Some(name_c));
        let name = raw_name.trim();
        if name.is_empty() {
            continue;
        }
        let start = parse_datetime(cell(r, start_c));
        let finish = parse_datetime(cell(r, finish_c));
        if let Some(s) = start {
            first_start = Some(first_start.map_or(s.date(), |d: NaiveDate| d.min(s.date())));
        }
        let level = parse_wbs_level(cell(r, wbs_c))
            .or_else(|| cell(r, outline_c).trim().parse::<u32>().ok().filter(|n| *n >= 1))
            .unwrap_or_else(|| (leading_spaces(raw_name) / indent_unit + 1) as u32);
        let milestone = parse_bool(cell(r, ms_c));
        let percent = parse_percent(cell(r, pct_c));
        let deadline = parse_datetime(cell(r, deadline_c));
        let duration = if milestone {
            0
        } else if let Some(d) = proj.parse_dur(cell(r, dur_c)) {
            d.max(0)
        } else if let (Some(s), Some(f)) = (start, finish) {
            let f = if f.time() == NaiveTime::MIN { proj.calendar().day_end(f.date()) } else { f };
            if f > s {
                proj.calendar().work_between(s, f).max(0)
            } else {
                DAY_MIN
            }
        } else {
            DAY_MIN
        };
        let custom = custom_cols
            .iter()
            .map(|(c, numeric)| {
                let v = cell(r, Some(*c));
                if *numeric {
                    parse_number(v).map(fmt_custom_number).unwrap_or_else(|| v.trim().to_string())
                } else {
                    v.trim().to_string()
                }
            })
            .collect();
        drafts.push(Draft {
            name: name.to_string(),
            level,
            duration,
            start,
            finish,
            percent,
            notes: cell(r, notes_c).to_string(),
            deadline,
            milestone,
            resources: cell(r, res_c).to_string(),
            preds: cell(r, pred_c).to_string(),
            external_id: cell(r, id_c).trim().to_string(),
            wbs: cell(r, wbs_c).trim().to_string(),
            custom,
        });
    }
    if drafts.is_empty() {
        return Err("This CSV has headings but no tasks.".into());
    }

    proj.start = first_start.unwrap_or(today);

    // Create the tasks first, then links and people, so a link can point anywhere in the file.
    let mut id_map: Vec<(String, usize)> = vec![];
    let mut wbs_map: Vec<(String, usize)> = vec![];
    let mut name_map: Vec<(String, usize)> = vec![];
    for (idx, d) in drafts.iter().enumerate() {
        let uid = proj.alloc_uid();
        let mut t = Task::new(uid, &d.name, d.duration);
        t.level = d.level;
        t.milestone = d.milestone;
        t.notes = d.notes.trim().to_string();
        t.deadline = d.deadline.map(|dt| if dt.time() == NaiveTime::MIN { proj.calendar().day_end(dt.date()) } else { dt });
        if let Some(pct) = d.percent {
            t.percent = pct;
            if pct > 0 {
                if let Some(s) = d.start {
                    t.actual_start = Some(s);
                }
                if pct >= 100 {
                    if let Some(f) = d.finish {
                        t.actual_finish = Some(if f.time() == NaiveTime::MIN { proj.calendar().day_end(f.date()) } else { f });
                    }
                }
            }
        }
        if !d.external_id.is_empty() {
            id_map.push((d.external_id.clone(), idx));
        } else {
            // Without an ID column, predecessor numbers refer to rows, as PlanDeck's export does.
            id_map.push(((idx + 1).to_string(), idx));
        }
        if !d.wbs.is_empty() {
            wbs_map.push((d.wbs.clone(), idx));
        }
        name_map.push((d.name.to_lowercase(), idx));
        proj.tasks.push(t);
        for (k, v) in d.custom.iter().enumerate() {
            if !v.is_empty() {
                proj.set_custom_value(idx, k, v.clone());
            }
        }
    }
    proj.normalize_levels();
    proj.next_uid = proj.tasks.iter().map(|t| t.uid).max().unwrap_or(0) + 1;

    // People become resources; unknown names are created as they are met.
    for (i, d) in drafts.iter().enumerate() {
        if !d.resources.trim().is_empty() {
            proj.set_resource_names(i, &d.resources);
        }
    }
    // Links by ID, WBS number or task name, with the usual "2FS+1 day" suffixes.
    for (i, d) in drafts.iter().enumerate() {
        if d.preds.trim().is_empty() {
            continue;
        }
        for part in d.preds.split([',', ';']) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (idx, rest) = resolve_predecessor(part, &id_map, &wbs_map, &name_map);
            let Some(idx) = idx else { continue };
            if idx == i {
                continue;
            }
            let spec = format!("{}{}", idx + 1, rest);
            if let Ok(links) = proj.parse_links(i, &spec) {
                proj.tasks[i].preds.extend(links);
            }
        }
    }
    // loops, as the other formats drop them (one link at a time is slow on a long file)
    proj.drop_direct_cycles();
    proj.next_res_uid = proj.resources.iter().map(|r| r.uid).max().unwrap_or(0) + 1;

    proj.schedule();
    for (i, d) in drafts.iter().enumerate() {
        if let Some(pct) = d.percent {
            if pct > 0 {
                proj.set_percent(i, pct);
            }
        }
    }
    proj.schedule();
    // Tasks given a later start than the links explain keep it, as every other import does.
    let file_starts: std::collections::HashMap<u32, NaiveDateTime> = drafts
        .iter()
        .enumerate()
        .filter_map(|(i, d)| d.start.map(|s| (proj.tasks[i].uid, s)))
        .collect();
    proj.keep_file_starts(&file_starts);
    Ok(proj)
}

/// A field of a record, or "" when the row is short.
fn cell(r: &[String], c: Option<usize>) -> &str {
    c.and_then(|i| r.get(i)).map(|s| s.as_str()).unwrap_or("")
}

fn next_field(kind: &str, count: usize, used: &[u16]) -> Option<String> {
    (1..=count)
        .map(|n| format!("{kind}{n}"))
        .find(|name| task_field_id(name).is_some_and(|id| !used.contains(&id)))
}

/// Find a heading by any of its names, ignoring case, spaces and punctuation.
fn find_col(header: &[String], keys: &[&str]) -> Option<usize> {
    header.iter().position(|h| keys.contains(&normalize(h).as_str()))
}

fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

fn leading_spaces(s: &str) -> usize {
    s.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// "1.2.3" is level 3. Anything that isn't a dotted number gives `None`.
fn parse_wbs_level(s: &str) -> Option<u32> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split('.').collect();
    if parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        Some(parts.len() as u32)
    } else {
        None
    }
}

fn parse_bool(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "yes" | "y" | "true" | "x" | "1" | "milestone")
}

/// "50" and "50%" are 50; a decimal share such as "0.5" is 50 too.
fn parse_percent(s: &str) -> Option<u8> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let pct = s.ends_with('%');
    let v: f64 = s.trim_end_matches('%').trim().replace(',', ".").parse().ok()?;
    let v = if !pct && v > 0.0 && v <= 1.0 && s.contains('.') { v * 100.0 } else { v };
    Some(v.round().clamp(0.0, 100.0) as u8)
}

fn parse_number(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('%').trim();
    if let Ok(v) = s.parse() {
        return Some(v);
    }
    let body = s.trim_start_matches(['-', '+']);
    let groups: Vec<&str> = body.split(',').collect();
    if groups.len() > 1 {
        // "1,234" and "12,345,678" are thousands; "1,5" and "12,50" are a decimal comma.
        if groups[1..].iter().all(|g| g.len() == 3) {
            return s.replace(',', "").parse().ok();
        }
        if groups.len() == 2 && !groups[1].is_empty() {
            return s.replace(',', ".").parse().ok();
        }
    }
    None
}

fn parse_datetime(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    const DATE_TIME: &[&str] = &["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y/%m/%d %H:%M", "%m/%d/%Y %H:%M", "%d.%m.%Y %H:%M"];
    const DATE: &[&str] = &["%Y-%m-%d", "%Y/%m/%d", "%m/%d/%Y", "%d.%m.%Y"];
    for f in DATE_TIME {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, f) {
            return Some(dt);
        }
    }
    for f in DATE {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return d.and_hms_opt(0, 0, 0);
        }
    }
    None
}

/// Find an external reference (ID, WBS number or task name) and the rest of the link text
/// ("FS+1 day"). Names have no suffix and match the whole part.
fn resolve_predecessor<'a>(
    part: &'a str,
    ids: &[(String, usize)],
    wbs: &[(String, usize)],
    names: &[(String, usize)],
) -> (Option<usize>, &'a str) {
    let lower = part.to_lowercase();
    if let Some((_, idx)) = ids.iter().find(|(id, _)| id.eq_ignore_ascii_case(part)) {
        return (Some(*idx), "");
    }
    if let Some((_, idx)) = wbs.iter().find(|(w, _)| w.eq_ignore_ascii_case(part)) {
        return (Some(*idx), "");
    }
    let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        if let Some((_, idx)) = ids.iter().find(|(id, _)| id == &digits) {
            return (Some(*idx), &part[digits.len()..]);
        }
        if let Some((_, idx)) = wbs.iter().find(|(w, _)| w == &digits) {
            return (Some(*idx), &part[digits.len()..]);
        }
    }
    // A WBS number with a link suffix: "1.2FS+1 day".
    for (w, idx) in wbs {
        let Some((head, rest)) = part.split_at_checked(w.len()) else { continue };
        if w.is_ascii() && !rest.is_empty() && head.eq_ignore_ascii_case(w) {
            let rest = rest.trim_start();
            let kind = rest.to_uppercase();
            if kind.starts_with("FS") || kind.starts_with("SS") || kind.starts_with("FF") || kind.starts_with("SF") {
                return (Some(*idx), &part[w.len()..]);
            }
        }
    }
    if let Some((_, idx)) = names.iter().find(|(n, _)| *n == lower) {
        return (Some(*idx), "");
    }
    // "Task name FS+1 day": try the longest name that starts the part.
    let mut best: Option<(usize, usize)> = None;
    if part.is_ascii() {
        for (n, idx) in names {
            if !n.is_ascii() || !lower.starts_with(n.as_str()) || n.len() >= lower.len() {
                continue;
            }
            let rest = part[n.len()..].trim_start();
            let kind = rest.to_uppercase();
            if (kind.starts_with("FS") || kind.starts_with("SS") || kind.starts_with("FF") || kind.starts_with("SF"))
                && best.is_none_or(|(len, _)| n.len() > len)
            {
                best = Some((n.len(), *idx));
            }
        }
    }
    match best {
        Some((len, idx)) => (Some(idx), &part[len..]),
        None => (None, ""),
    }
}

// ---------------------------------------------------------------------------
// CSV records
// ---------------------------------------------------------------------------

/// The delimiter the first line uses: comma, semicolon or tab.
fn detect_delimiter(text: &str) -> char {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let (mut comma, mut semi, mut tab) = (0, 0, 0);
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => comma += 1,
            ';' if !quoted => semi += 1,
            '\t' if !quoted => tab += 1,
            _ => {}
        }
    }
    if tab > comma && tab > semi {
        '\t'
    } else if semi > comma {
        ';'
    } else {
        ','
    }
}

/// Split text into records and fields following RFC 4180: quoted fields may hold the delimiter,
/// doubled quotes and line breaks. A quote that is never closed is an error, as it would
/// otherwise take in the rest of the file. Fields lose the `'` that `guard` put before them.
fn parse_records(text: &str, delim: char) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    // the line the open quote is on
    let (mut line, mut quote_line) = (1, 1);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            line += 1;
        }
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() => {
                    quoted = true;
                    quote_line = line;
                }
                '"' => field.push('"'),
                c if c == delim => {
                    row.push(unguard(std::mem::take(&mut field)));
                }
                '\r' | '\n' => {
                    if c == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                        line += 1;
                    }
                    row.push(unguard(std::mem::take(&mut field)));
                    rows.push(std::mem::take(&mut row));
                }
                _ => field.push(c),
            }
        }
    }
    if quoted {
        return Err(format!("This CSV file can't be read: a quoted value on line {quote_line} has no closing quote (\")."));
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(unguard(field));
        rows.push(row);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_columns_of_a_spreadsheet() {
        let text = "Task;Owner;Due;Estimate;Depends on;Progress;Notes\n\
                    Plan;;;5 days;;;\n\
                    Design;Alex;2026-02-10;3 days;;50%;Wireframes\n\
                    Build;Sam;2026-02-20;4 days;Design;0;Waits for design\n";
        let p = read_csv(text, "Launch").unwrap();
        assert_eq!(p.name, "Launch");
        assert_eq!(p.source, "CSV");
        assert_eq!(p.tasks.len(), 3);
        assert_eq!(p.tasks[0].level, 1);
        assert_eq!(p.tasks[0].duration, 5 * DAY_MIN);
        assert_eq!(p.tasks[1].notes, "Wireframes");
        assert_eq!(p.tasks[1].percent, 50);
        assert_eq!(p.tasks[2].preds.len(), 1);
        assert_eq!(p.tasks[2].preds[0].pred, p.tasks[1].uid);
        assert_eq!(p.tasks[0].assignments.len(), 0);
        assert_eq!(p.tasks[1].assignments.len(), 1);
        assert_eq!(p.res_by_uid(p.tasks[1].assignments[0].res).unwrap().name, "Alex");
        // "Due" is read as a deadline at the end of the day.
        let deadline = p.tasks[1].deadline.unwrap();
        assert_eq!(deadline.date(), NaiveDate::from_ymd_opt(2026, 2, 10).unwrap());
        assert!(deadline.time() > NaiveTime::from_hms_opt(12, 0, 0).unwrap());
    }

    #[test]
    fn links_in_a_loop_are_dropped_and_a_long_file_reads_quickly() {
        // A after C, B after A, C after B: the last link closes the loop
        let p = read_csv("Task;Depends on\nA;C\nB;A\nC;B\n", "x").unwrap();
        let links: Vec<(u32, u32)> = p.tasks.iter().flat_map(|t| t.preds.iter().map(move |l| (l.pred, t.uid))).collect();
        assert_eq!(links.len(), 2, "{links:?}");
        // a long chain, each task after the one before
        let mut text = String::from("Task;Depends on\nTask 1;\n");
        for k in 2..=3000 {
            text += &format!("Task {k};{}\n", k - 1);
        }
        let t = std::time::Instant::now();
        let p = read_csv(&text, "x").unwrap();
        assert!(p.tasks.iter().skip(1).all(|t| t.preds.len() == 1));
        // it took more than ten seconds in a debug build when each link was checked on its own
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }

    #[test]
    fn a_plan_survives_the_csv_round_trip() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let mut p = Project::sample(today);
        p.schedule();
        let names: Vec<String> = p.tasks.iter().map(|t| t.name.clone()).collect();
        let levels: Vec<u32> = p.tasks.iter().map(|t| t.level).collect();
        let durations: Vec<i64> = p.tasks.iter().map(|t| t.duration).collect();
        let mut back = read_csv(&crate::xmlio::write_csv(&p), "Office Relocation").unwrap();
        back.schedule();
        assert_eq!(back.name, "Office Relocation");
        assert_eq!(back.tasks.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), names);
        assert_eq!(back.tasks.iter().map(|t| t.level).collect::<Vec<_>>(), levels);
        assert_eq!(back.tasks.iter().map(|t| t.duration).collect::<Vec<_>>(), durations);
        // links and people come back too
        assert_eq!(back.tasks[2].preds.len(), p.tasks[2].preds.len());
        assert_eq!(back.resources.len(), p.resources.len());
        assert_eq!(back.tasks[0].percent, p.tasks[0].percent);
    }

    #[test]
    fn names_columns_and_lengths_come_back() {
        let p = read_csv("WBS,Task,Depends on\n1,Étude,\n2,Build,Étude\n", "x").unwrap();
        assert_eq!(p.tasks[1].preds.len(), 1);

        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let leaf = p.tasks.iter().position(|t| !t.summary).unwrap();
        p.tasks[leaf].duration = 45;
        p.custom_fields.push(CustomField { name: "Status".into(), field: "Text1".into(), field_id: 0x0B40_0000 + 51, numeric: false });
        p.set_custom_value(leaf, 0, "On hold".into());
        p.schedule();
        let back = read_csv(&crate::xmlio::write_csv(&p), "x").unwrap();
        assert_eq!(back.tasks[leaf].duration, 45);
        assert_eq!(back.custom_fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Status"]);
        assert_eq!(back.custom_value(leaf, 0), "On hold");
    }

    #[test]
    fn formulas_are_kept_from_spreadsheets_and_come_back_as_text() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let leaf = p.tasks.iter().position(|t| !t.summary && t.level == 1).unwrap_or(0);
        p.tasks[leaf].name = "=HYPERLINK(\"http://x\",\"y\")".into();
        p.custom_fields.push(CustomField { name: "Note".into(), field: "Text1".into(), field_id: 0x0B40_0000 + 51, numeric: false });
        p.custom_fields.push(CustomField { name: "Score".into(), field: "Number1".into(), field_id: 0x0B40_0000 + 87, numeric: true });
        let values = ["@SUM(A1)", "'=already quoted", "+1+2", "\tcmd", "'plain", "-x"];
        for (i, v) in values.iter().enumerate() {
            p.set_custom_value(i, 0, v.to_string());
        }
        p.set_custom_value(0, 1, "-5".into());
        p.schedule();
        let csv = crate::xmlio::write_csv(&p);
        assert!(csv.contains("\"'=HYPERLINK("));
        assert!(csv.contains("\"'@SUM(A1)\""));
        assert!(csv.contains("\"-5\""), "numbers keep their sign: {csv}");
        let back = read_csv(&csv, "x").unwrap();
        assert_eq!(back.tasks[leaf].name, p.tasks[leaf].name);
        for (i, v) in values.iter().enumerate() {
            assert_eq!(back.custom_value(i, 0), v.trim(), "{v}");
        }
        assert_eq!(back.custom_value(0, 1), "-5");
    }

    #[test]
    fn an_unclosed_quote_is_an_error() {
        let e = read_csv("Task,Duration\nDesign,2 days\n\"Build,3 days\nTest,1 day\n", "x").unwrap_err();
        assert!(e.contains("line 3"), "{e}");
    }
}
