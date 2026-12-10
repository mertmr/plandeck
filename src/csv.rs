//! Reading and writing a task list as CSV/TSV, the kind a spreadsheet exports.

use crate::model::*;
use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime};
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Col { Name, Duration, Start, Finish, Pred, Resource, Percent, Notes, Wbs, Outline, Id, Milestone, Deadline, Ignored }

const HEADINGS: &[(Col, &[&str])] = &[
    (Col::Name, &["taskname", "name", "task", "title", "activity", "item"]),
    (Col::Duration, &["duration", "days", "length", "estimate", "plannedduration", "effort"]),
    (Col::Start, &["start", "startdate", "begin", "begindate", "earlieststart"]),
    (Col::Finish, &["finish", "finishdate", "end", "enddate", "completedon"]),
    (Col::Pred, &["predecessors", "predecessor", "predecessorids", "depends", "dependson", "dependencies", "after", "blockedby", "prereq", "prereqs"]),
    (Col::Resource, &["resourcenames", "resources", "resource", "assignedto", "assigned", "people", "assignee", "assignees", "owner", "owners", "team", "whodoesit"]),
    (Col::Percent, &["complete", "percentcomplete", "percentcompleted", "pctcomplete", "percentdone", "progress", "done"]),
    (Col::Notes, &["notes", "note", "description", "comments", "comment", "details"]),
    (Col::Wbs, &["wbs", "wbsid", "wbsnumber", "outlinenumber"]),
    (Col::Outline, &["outlinelevel", "level", "indent", "indentation"]),
    (Col::Id, &["id", "taskid", "uid", "uniqueid", "row"]),
    (Col::Milestone, &["milestone", "ismilestone"]),
    (Col::Deadline, &["deadline", "due", "duedate", "dueon", "mustfinishby"]),
    (Col::Ignored, &["cost", "totalcost", "fixedcost", "status"]),
];

pub const CUSTOM_SUFFIX: &str = " (custom)";

fn is_risky(s: &str) -> bool { s.trim_start_matches('\'').starts_with(['=', '+', '-', '@', '\t', '\r']) }

pub fn guard(s: &str) -> std::borrow::Cow<'_, str> {
    if is_risky(s) && !s.trim().parse::<f64>().is_ok_and(|v| v.is_finite()) { format!("'{s}").into() } else { s.into() }
}

fn unguard(s: String) -> String { if let Some(r) = s.strip_prefix('\'').filter(|r| is_risky(r)) { r.to_string() } else { s } }
fn heading_col(h: &str) -> Option<Col> { let n = normalize(h); HEADINGS.iter().find(|(_, ks)| ks.contains(&n.as_str())).map(|&(c, _)| c) }
pub fn is_known_heading(h: &str) -> bool { heading_col(h).is_some() }

/// Export the task list as CSV (opens in any spreadsheet).
pub fn write_csv(p: &Project) -> String {
    let q = |s: &str| format!("\"{}\"", guard(s).replace('"', "\"\""));
    let mut out = String::from("ID,WBS,Task Name,Duration,Start,Finish,Predecessors,Resource Names,% Complete,Cost");
    for f in &p.custom_fields {
        let _ = write!(out, ",{}", q(&format!("{}{}", f.name, if is_known_heading(&f.name) { CUSTOM_SUFFIX } else { "" })));
    }
    out.push('\n');
    let dur = |min: i64| {
        let days = p.fmt_dur(min);
        if p.parse_dur(&days) == Some(min) { return days; }
        let hrs = format!("{} hrs", fmt_num(min as f64 / 60.0));
        if min % 60 == 0 || p.parse_dur(&hrs) == Some(min) { hrs } else { format!("{min} mins") }
    };
    let (wbs, roll, rows) = (p.wbs_numbers(), p.rollup_cost_work(), p.rows_by_uid());
    for (i, t) in p.tasks.iter().enumerate() {
        let _ = write!(out, "{},{},{},{},{},{},{},{},{}%,{:.2}",
            i + 1, q(&wbs[i]), q(&format!("{}{}", "  ".repeat(t.level as usize - 1), t.name)),
            q(&dur(t.duration)), t.start.format("%Y-%m-%d %H:%M"), t.finish.format("%Y-%m-%d %H:%M"),
            q(&p.pred_text_in(t, &rows)), q(&p.resource_names(t)), t.percent, roll[i].0);
        for k in 0..p.custom_fields.len() { let _ = write!(out, ",{}", q(p.custom_value(i, k))); }
        out.push('\n');
    }
    out
}

/// Read a CSV (or semicolon or tab separated) task list.
pub fn read_csv(text: &str, fallback_name: &str) -> Result<Project, String> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() { return Err("This CSV file is empty.".into()); }
    let mut rows = parse_records(text, detect_delimiter(text))?;
    while rows.last().is_some_and(|r| r.iter().all(|f| f.trim().is_empty())) { rows.pop(); }
    let header_at = (0..rows.len().min(10)).find(|&i| rows[i].iter().any(|h| heading_col(h) == Some(Col::Name)))
        .ok_or_else(|| "This file doesn't look like a task list: no Task Name (or Name) column was found.".to_string())?;
    let (header, body) = (&rows[header_at], &rows[header_at + 1..]);
    if body.is_empty() { return Err("This CSV has headings but no tasks.".into()); }
    let (mut cols, mut known) = ([None::<usize>; 13], vec![]);
    for (i, h) in header.iter().enumerate() {
        match heading_col(h) {
            Some(Col::Ignored) => known.push(i),
            Some(c) if cols[c as usize].is_none() => { cols[c as usize] = Some(i); known.push(i); }
            _ => {}
        }
    }
    fn cell<'a>(r: &'a [String], cols: &[Option<usize>; 13], c: Col) -> &'a str { cols[c as usize].and_then(|i| r.get(i)).map(String::as_str).unwrap_or("") }
    let today = Local::now().date_naive();
    let mut proj = Project::new_blank(today);
    (proj.source, proj.name) = ("CSV".into(), fallback_name.to_string());
    let mut used_fields = vec![];
    let custom_cols: Vec<(usize, bool)> = (0..header.len()).filter(|i| !known.contains(i) && !header[*i].trim().is_empty()).filter_map(|c| {
        let vals: Vec<&str> = body.iter().filter_map(|r| r.get(c)).map(|v| v.trim()).filter(|v| !v.is_empty()).collect();
        let numeric = !vals.is_empty() && vals.iter().all(|v| parse_number(v).is_some());
        let field = (1..=if numeric { 20 } else { 30 }).map(|n| format!("{}{n}", if numeric { "Number" } else { "Text" }))
            .find(|name| task_field_id(name).is_some_and(|id| !used_fields.contains(&id)))?;
        let id = task_field_id(&field)?;
        used_fields.push(id);
        let name = header[c].trim();
        proj.custom_fields.push(CustomField { name: name.strip_suffix(CUSTOM_SUFFIX).unwrap_or(name).to_string(), field, field_id: 0x0B40_0000 + id as u32, numeric });
        Some((c, numeric))
    }).collect();
    let indent_unit = body.iter().map(|r| leading_spaces(cell(r, &cols, Col::Name))).filter(|&n| n > 0).min().unwrap_or(2).max(1);
    let cal = proj.calendar();
    let end_of = |dt: NaiveDateTime| if dt.time() == NaiveTime::MIN { cal.day_end(dt.date()) } else { dt };
    let (mut first_start, mut file_starts) = (None::<NaiveDate>, HashMap::new());
    let (mut id_map, mut wbs_map, mut name_map, mut post) = (vec![], vec![], vec![], vec![]);
    for r in body {
        let raw_name = cell(r, &cols, Col::Name);
        let name = raw_name.trim();
        if name.is_empty() { continue; }
        let (start, finish) = (parse_dt(cell(r, &cols, Col::Start)), parse_dt(cell(r, &cols, Col::Finish)));
        if let Some(s) = start { first_start = Some(first_start.map_or(s.date(), |d| d.min(s.date()))); }
        let level = parse_wbs_level(cell(r, &cols, Col::Wbs))
            .or_else(|| cell(r, &cols, Col::Outline).trim().parse::<u32>().ok().filter(|&n| n >= 1))
            .unwrap_or_else(|| (leading_spaces(raw_name) / indent_unit + 1) as u32);
        let ms_s = cell(r, &cols, Col::Milestone).trim();
        let (milestone, percent) = (flag_is_set(ms_s) || ms_s.eq_ignore_ascii_case("milestone"), parse_percent(cell(r, &cols, Col::Percent)));
        let duration = if milestone { 0 }
            else if let Some(d) = proj.parse_dur(cell(r, &cols, Col::Duration)) { d.max(0) }
            else if let (Some(s), Some(f)) = (start, finish) { let f = end_of(f); if f > s { cal.work_between(s, f).max(0) } else { DAY_MIN } }
            else { DAY_MIN };
        let (idx, uid) = (proj.tasks.len(), proj.alloc_uid());
        let mut t = Task::new(uid, name, duration);
        (t.level, t.milestone, t.notes, t.deadline) = (level, milestone, cell(r, &cols, Col::Notes).trim().to_string(), parse_dt(cell(r, &cols, Col::Deadline)).map(end_of));
        if let Some(pct) = percent { t.percent = pct; if pct > 0 { t.actual_start = start; if pct >= 100 { t.actual_finish = finish.map(end_of); } } }
        t.custom = custom_cols.iter().map(|&(c, numeric)| {
            let v = r.get(c).map(String::as_str).unwrap_or("");
            if numeric { parse_number(v).map(fmt_custom_number).unwrap_or_else(|| v.trim().to_string()) } else { v.trim().to_string() }
        }).collect();
        while t.custom.last().is_some_and(String::is_empty) { t.custom.pop(); }
        proj.tasks.push(t);
        if let Some(s) = start { file_starts.insert(uid, s); }
        let (ext_id, wbs) = (cell(r, &cols, Col::Id).trim(), cell(r, &cols, Col::Wbs).trim());
        id_map.push((if ext_id.is_empty() { (idx + 1).to_string() } else { ext_id.to_string() }, idx));
        if !wbs.is_empty() { wbs_map.push((wbs.to_string(), idx)); }
        name_map.push((name.to_lowercase(), idx));
        post.push((cell(r, &cols, Col::Resource), cell(r, &cols, Col::Pred), percent));
    }
    if proj.tasks.is_empty() { return Err("This CSV has headings but no tasks.".into()); }
    proj.start = first_start.unwrap_or(today);
    proj.normalize_levels();
    for (i, &(res, preds, _)) in post.iter().enumerate() {
        if !res.trim().is_empty() { proj.set_resource_names(i, res); }
        for part in preds.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
            if let (Some(idx), rest) = resolve_predecessor(part, &id_map, &wbs_map, &name_map) {
                if idx != i { if let Ok(links) = proj.parse_links(i, &format!("{}{rest}", idx + 1)) { proj.tasks[i].preds.extend(links); } }
            }
        }
    }
    proj.drop_direct_cycles();
    proj.schedule();
    for (i, &(_, _, pct)) in post.iter().enumerate() { if let Some(p) = pct.filter(|&p| p > 0) { proj.set_percent(i, p); } }
    proj.keep_file_starts(&file_starts);
    Ok(proj)
}

fn normalize(s: &str) -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() }
fn leading_spaces(s: &str) -> usize { s.chars().take_while(|&c| c == ' ' || c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum() }
fn parse_wbs_level(s: &str) -> Option<u32> {
    let parts: Vec<&str> = s.trim().split('.').collect();
    (!s.trim().is_empty() && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))).then_some(parts.len() as u32)
}
fn parse_percent(s: &str) -> Option<u8> {
    let s = s.trim();
    let v: f64 = s.trim_end_matches('%').trim().replace(',', ".").parse().ok()?;
    Some((if !s.ends_with('%') && v > 0.0 && v <= 1.0 && s.contains('.') { v * 100.0 } else { v }).round().clamp(0.0, 100.0) as u8)
}
fn parse_number(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('%').trim();
    if let Ok(v) = s.parse() { return Some(v); }
    let g: Vec<&str> = s.trim_start_matches(['-', '+']).split(',').collect();
    if g.len() > 1 && g[1..].iter().all(|x| x.len() == 3) { s.replace(',', "").parse().ok() }
    else if g.len() == 2 && !g[1].is_empty() { s.replace(',', ".").parse().ok() } else { None }
}
fn parse_dt(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    (!s.is_empty()).then(|| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok()
        .or_else(|| parse_datetime(s).map(|(d, t)| d.and_time(t.unwrap_or(NaiveTime::MIN))))).flatten()
}

fn resolve_predecessor<'a>(part: &'a str, ids: &[(String, usize)], wbs: &[(String, usize)], names: &[(String, usize)]) -> (Option<usize>, &'a str) {
    let has_kind = |s: &str| s.trim_start().get(..2).is_some_and(|h| LinkType::ALL.iter().any(|k| h.eq_ignore_ascii_case(k.label())));
    if let Some(&(_, i)) = ids.iter().chain(wbs).find(|(k, _)| k.eq_ignore_ascii_case(part)) { return (Some(i), ""); }
    let dlen = part.bytes().take_while(u8::is_ascii_digit).count();
    if dlen > 0 { if let Some(&(_, i)) = ids.iter().chain(wbs).find(|(k, _)| k == &part[..dlen]) { return (Some(i), &part[dlen..]); } }
    if let Some((i, rest)) = wbs.iter().filter(|(w, _)| w.is_ascii())
        .find_map(|&(ref w, i)| part.split_at_checked(w.len()).filter(|&(h, r)| !r.is_empty() && h.eq_ignore_ascii_case(w) && has_kind(r)).map(|(_, r)| (i, r)))
    { return (Some(i), rest); }
    let lower = part.to_lowercase();
    if let Some(&(_, i)) = names.iter().find(|(n, _)| *n == lower) { return (Some(i), ""); }
    if part.is_ascii() {
        if let Some((len, i)) = names.iter().filter(|(n, _)| n.is_ascii() && n.len() < lower.len() && lower.starts_with(n.as_str()) && has_kind(&part[n.len()..]))
            .fold(None, |best: Option<(usize, usize)>, &(ref n, i)| if best.is_none_or(|(l, _)| n.len() > l) { Some((n.len(), i)) } else { best })
        { return (Some(i), &part[len..]); }
    }
    (None, "")
}

fn detect_delimiter(text: &str) -> char {
    let (mut comma, mut semi, mut tab, mut quoted) = (0, 0, 0, false);
    for c in text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars() {
        match c { '"' => quoted = !quoted, ',' if !quoted => comma += 1, ';' if !quoted => semi += 1, '\t' if !quoted => tab += 1, _ => {} }
    }
    if tab > comma && tab > semi { '\t' } else if semi > comma { ';' } else { ',' }
}

fn parse_records(text: &str, delim: char) -> Result<Vec<Vec<String>>, String> {
    let (mut rows, mut row, mut field, mut quoted, mut line, mut qline) = (vec![], vec![], String::new(), false, 1, 1);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' { line += 1; }
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => { field.push('"'); chars.next(); }
            '"' if quoted => quoted = false,
            _ if quoted => field.push(c),
            '"' if field.is_empty() => { quoted = true; qline = line; }
            c if c == delim => row.push(unguard(std::mem::take(&mut field))),
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') { chars.next(); line += 1; }
                row.push(unguard(std::mem::take(&mut field)));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if quoted { return Err(format!("This CSV file can't be read: a quoted value on line {qline} has no closing quote (\").")); }
    if !field.is_empty() || !row.is_empty() { row.push(unguard(field)); rows.push(row); }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test] fn reads_the_columns_of_a_spreadsheet() {
        let p = read_csv("Task;Owner;Due;Estimate;Depends on;Progress;Notes\nPlan;;;5 days;;;\nDesign;Alex;2026-02-10;3 days;;50%;Wireframes\nBuild;Sam;2026-02-20;4 days;Design;0;Waits for design\n", "Launch").unwrap();
        assert_eq!((p.name.as_str(), p.source.as_str(), p.tasks.len(), p.tasks[0].level, p.tasks[0].duration), ("Launch", "CSV", 3, 1, 5 * DAY_MIN));
        assert_eq!((p.tasks[1].notes.as_str(), p.tasks[1].percent, p.tasks[2].preds.len(), p.tasks[2].preds[0].pred), ("Wireframes", 50, 1, p.tasks[1].uid));
        assert_eq!((p.tasks[0].assignments.len(), p.tasks[1].assignments.len(), p.res_by_uid(p.tasks[1].assignments[0].res).unwrap().name.as_str()), (0, 1, "Alex"));
        let dl = p.tasks[1].deadline.unwrap();
        assert!(dl.date() == NaiveDate::from_ymd_opt(2026, 2, 10).unwrap() && dl.time() > NaiveTime::from_hms_opt(12, 0, 0).unwrap());
    }

    #[test] fn links_in_a_loop_are_dropped_and_a_long_file_reads_quickly() {
        let p = read_csv("Task;Depends on\nA;C\nB;A\nC;B\n", "x").unwrap();
        assert_eq!(p.tasks.iter().flat_map(|t| &t.preds).count(), 2);
        let mut text = String::from("Task;Depends on\nTask 1;\n");
        for k in 2..=3000 { let _ = writeln!(text, "Task {k};{}", k - 1); }
        let t = std::time::Instant::now();
        let p = read_csv(&text, "x").unwrap();
        assert!(p.tasks.iter().skip(1).all(|t| t.preds.len() == 1) && t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }

    #[test] fn a_plan_survives_the_csv_round_trip() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        p.schedule();
        let (names, levels, durs): (Vec<_>, Vec<_>, Vec<_>) = (p.tasks.iter().map(|t| t.name.clone()).collect(), p.tasks.iter().map(|t| t.level).collect(), p.tasks.iter().map(|t| t.duration).collect());
        let mut back = read_csv(&crate::xmlio::write_csv(&p), "Office Relocation").unwrap();
        back.schedule();
        assert_eq!((back.name.as_str(), back.tasks[2].preds.len(), back.resources.len(), back.tasks[0].percent), ("Office Relocation", p.tasks[2].preds.len(), p.resources.len(), p.tasks[0].percent));
        assert_eq!((back.tasks.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), back.tasks.iter().map(|t| t.level).collect::<Vec<_>>(), back.tasks.iter().map(|t| t.duration).collect::<Vec<_>>()), (names, levels, durs));
    }

    #[test] fn names_columns_and_lengths_come_back() {
        assert_eq!(read_csv("WBS,Task,Depends on\n1,Étude,\n2,Build,Étude\n", "x").unwrap().tasks[1].preds.len(), 1);
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let leaf = p.tasks.iter().position(|t| !t.summary).unwrap();
        p.tasks[leaf].duration = 45;
        p.custom_fields.push(CustomField { name: "Status".into(), field: "Text1".into(), field_id: 0x0B40_0000 + 51, numeric: false });
        p.set_custom_value(leaf, 0, "On hold".into());
        p.schedule();
        let back = read_csv(&crate::xmlio::write_csv(&p), "x").unwrap();
        assert_eq!((back.tasks[leaf].duration, back.custom_fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), back.custom_value(leaf, 0)), (45, vec!["Status"], "On hold"));
    }

    #[test] fn formulas_are_kept_from_spreadsheets_and_come_back_as_text() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let leaf = p.tasks.iter().position(|t| !t.summary && t.level == 1).unwrap_or(0);
        p.tasks[leaf].name = "=HYPERLINK(\"http://x\",\"y\")".into();
        p.custom_fields.extend([
            CustomField { name: "Note".into(), field: "Text1".into(), field_id: 0x0B40_0000 + 51, numeric: false },
            CustomField { name: "Score".into(), field: "Number1".into(), field_id: 0x0B40_0000 + 87, numeric: true },
        ]);
        let values = ["@SUM(A1)", "'=already quoted", "+1+2", "\tcmd", "'plain", "-x"];
        for (i, v) in values.iter().enumerate() { p.set_custom_value(i, 0, v.to_string()); }
        p.set_custom_value(0, 1, "-5".into());
        p.schedule();
        let csv = crate::xmlio::write_csv(&p);
        assert!(csv.contains("\"'=HYPERLINK(") && csv.contains("\"'@SUM(A1)\"") && csv.contains("\"-5\""), "numbers keep their sign: {csv}");
        let back = read_csv(&csv, "x").unwrap();
        assert_eq!((back.tasks[leaf].name.as_str(), back.custom_value(0, 1)), (p.tasks[leaf].name.as_str(), "-5"));
        for (i, v) in values.iter().enumerate() { assert_eq!(back.custom_value(i, 0), v.trim(), "{v}"); }
    }

    #[test] fn an_unclosed_quote_is_an_error() {
        assert!(read_csv("Task,Duration\nDesign,2 days\n\"Build,3 days\nTest,1 day\n", "x").unwrap_err().contains("line 3"));
    }
}
