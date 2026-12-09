//! PlanDeck from the command line: read, change, compare, merge, forecast and report on
//! Microsoft Project files without opening a window. `plandeck mcp` serves the same over the
//! Model Context Protocol so AI assistants can work with .mpp files (see `mcp.rs`).

use crate::diff::{compare, Comparison, TaskChangeKind};
use crate::forecast::{self, Spread};
use crate::recovery;
use crate::model::*;
use crate::report::Report;
use chrono::{Local, NaiveDate};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const COMMANDS: &[&str] = &[
    "info", "tasks", "convert", "diff", "merge", "forecast", "rescue", "report", "set", "add", "share",
    "mcp", "help",
];

const HELP: &str = "PlanDeck command line

  plandeck info <file> [--json]                 What's in a plan: dates, progress, health
  plandeck tasks <file> [--json]                The task list
  plandeck convert <in> <out>                   Save in another format (.mpp .xml .mpx .csv .ics .plandeck);
                                                CSV and TSV task lists open too
  plandeck diff <older> <newer> [--json]        What changed between two versions
  plandeck merge <base> <mine> <theirs> -o <out> [--theirs]
                                                Merge two copies that started from <base>; where
                                                both changed the same thing, yours wins (or theirs
                                                with --theirs). Lists the conflicts.
  plandeck forecast <file> [--runs N] [--spread exact|some|lots] [--json]
                                                Odds of finishing on time
  plandeck rescue <file> [--by DATE] [--task T] [--apply A -o out] [--json]
                                                Ways to get back on track: what to change so
                                                the project (or task T) is done by DATE. With
                                                no date: the first missed deadline, or else the
                                                baseline finish. --apply makes option A's changes
  plandeck report <file> [-o report.pdf|report.txt] [--since <older file>]
                                                A status report (text on screen, or a PDF)
  plandeck set <file> <task> field=value... [-o out]
                                                Change a task. <task> is its ID (row number),
                                                uid:N, or its name. Fields: name, duration,
                                                percent, start, deadline, notes, people, after,
                                                best, worst (best/worst case in days)
  plandeck add <file> \"<sentence>\" [-o out]     Add a task typed as a sentence, e.g.
                                                \"Bake cake 2 days after Buy flour @Sam\"
  plandeck share <file>                         A link that opens a copy of the plan in the
                                                browser version (the plan is inside the link)
  plandeck mcp                                  Serve these tools to AI assistants (MCP, stdio)

A .mpp file is changed in place, keeping what PlanDeck doesn't show; the first time, the
original is kept as \"<name> (backup).mpp\".
";

/// Run a command; returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");
    let rest = &args[1.min(args.len())..];
    let r = match cmd {
        "info" => info(rest),
        "tasks" => tasks(rest),
        "convert" => convert(rest),
        "diff" => diff_cmd(rest),
        "merge" => merge(rest),
        "forecast" => forecast_cmd(rest),
        "rescue" => rescue_cmd(rest),
        "report" => report_cmd(rest),
        "set" => set_cmd(rest),
        "add" => add_cmd(rest),
        "share" => share_cmd(rest),
        "mcp" => crate::mcp::serve().map(|_| String::new()),
        _ => Ok(HELP.to_string()),
    };
    match r {
        Ok(out) => {
            if !out.is_empty() {
                print!("{out}");
                if !out.ends_with('\n') {
                    println!();
                }
            }
            0
        }
        Err(e) => {
            eprintln!("plandeck {cmd}: {e}");
            1
        }
    }
}

// ---- small argument helpers ----

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn opt(args: &[String], names: &[&str]) -> Option<String> {
    args.iter()
        .position(|a| names.contains(&a.as_str()))
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// Arguments that aren't options (or option values).
fn positional(args: &[String]) -> Vec<String> {
    let with_value = ["-o", "--out", "--runs", "--spread", "--since", "--by", "--task", "--apply"];
    let mut out = vec![];
    let mut i = 0;
    while i < args.len() {
        if with_value.contains(&args[i].as_str()) {
            i += 2;
            continue;
        }
        if !args[i].starts_with("--") {
            out.push(args[i].clone());
        }
        i += 1;
    }
    out
}

fn need(pos: &[String], n: usize, usage: &str) -> Result<(), String> {
    if pos.len() < n {
        Err(format!("usage: plandeck {usage}"))
    } else {
        Ok(())
    }
}

/// Open and schedule a plan.
pub fn open(path: &Path) -> Result<Project, String> {
    let mut p = crate::files::open_any(path)?;
    if p.name.is_empty() {
        p.name = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
    }
    p.schedule();
    Ok(p)
}

/// Save `p` to `out`. When `from` is the .mpp file the plan was read from (as `base`), the
/// new file is written from it so nothing PlanDeck doesn't show is lost; saving over the
/// original keeps a backup the first time. The save is recorded in the time machine.
pub fn save(p: &Project, out: &Path, from: Option<(&Path, &Project)>) -> Result<String, String> {
    save_checked(p, out, from, None)
}

/// `save`, where `print` is the `files::fingerprint` of the .mpp file in `from` as it was read:
/// a file changed elsewhere since then isn't saved into.
pub fn save_checked(p: &Project, out: &Path, from: Option<(&Path, &Project)>, print: Option<u64>) -> Result<String, String> {
    let ext = out
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut note = String::new();
    if (ext == "mpp" || ext == "mpt")
        && out.exists()
        && from.is_some_and(|(src, _)| same_file(src, out))
    {
        let stem = out
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let backup = out.with_file_name(format!("{stem} (backup).{ext}"));
        if !backup.exists() && std::fs::copy(out, &backup).is_ok() {
            note = format!(
                "; the original was kept as \"{}\"",
                backup.file_name().unwrap_or_default().to_string_lossy()
            );
        }
    }
    // without `print` (a file read and saved straight away) changes made since aren't checked
    let mpp_base = from
        .filter(|(src, _)| {
            src.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("mpp") || e.eq_ignore_ascii_case("mpt"))
        })
        .map(|(src, b)| (src, b, print));
    let what = crate::files::save_any(p, out, mpp_base)?;
    let _ = crate::history::record(out, p);
    Ok(format!("Saved {} ({what}{note})", out.display()))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

// ---- JSON views shared with the MCP server ----

pub fn task_json(p: &Project, i: usize) -> Value {
    let t = &p.tasks[i];
    let wbs = p.wbs_numbers();
    let mut v = json!({
        "id": i + 1,
        "uid": t.uid,
        "wbs": wbs.get(i),
        "name": t.name,
        "level": t.level,
        "summary": t.summary,
        "milestone": t.is_milestone(),
        "duration": p.fmt_dur(t.duration),
        "duration_days": t.duration as f64 / p.minutes_per_day.max(1) as f64,
        "start": t.start.format("%Y-%m-%d %H:%M").to_string(),
        "finish": t.finish.format("%Y-%m-%d %H:%M").to_string(),
        "percent_complete": t.percent,
        "people": p.resource_names(t),
        "after": t.preds.iter().filter_map(|l| p.index_of_uid(l.pred)).map(|k| json!({"id": k + 1, "name": p.tasks[k].name})).collect::<Vec<_>>(),
        "critical": t.critical,
        "slack_days": t.slack as f64 / p.minutes_per_day.max(1) as f64,
    });
    if let Some(d) = t.deadline {
        v["deadline"] = json!(d.format("%Y-%m-%d").to_string());
    }
    if !t.notes.trim().is_empty() {
        v["notes"] = json!(t.notes);
    }
    if let Some((b, _, w)) = forecast::range_of(p, i) {
        let mpd = p.minutes_per_day.max(1) as f64;
        v["best_case_days"] = json!(b as f64 / mpd);
        v["worst_case_days"] = json!(w as f64 / mpd);
    }
    for (k, c) in p.custom_fields.iter().enumerate() {
        let val = p.custom_value(i, k);
        if !val.is_empty() && !c.name.starts_with("Best case") && !c.name.starts_with("Worst case")
        {
            v["custom"][&c.name] = json!(val);
        }
    }
    v
}

pub fn info_json(p: &Project) -> Value {
    let today = Local::now().date_naive();
    let r = Report::build(p, None, today, None);
    json!({
        "name": p.name,
        "manager": p.manager,
        "start": p.start_moment().format("%Y-%m-%d").to_string(),
        "finish": r.finish.format("%Y-%m-%d").to_string(),
        "tasks": r.total,
        "done": r.done,
        "percent_complete": (r.percent * 10.0).round() / 10.0,
        "health": r.health.label(),
        "people": p.resources.iter().map(|x| x.name.clone()).collect::<Vec<_>>(),
        "needs_attention": r.attention.iter().map(|l| format!("{}: {}", l.task, l.note)).collect::<Vec<_>>(),
        "source": p.source,
    })
}

pub fn comparison_json(c: &Comparison) -> Value {
    json!({
        "headline": c.headline(),
        "finish_before": c.finish_before.map(|d| d.format("%Y-%m-%d").to_string()),
        "finish_after": c.finish_after.map(|d| d.format("%Y-%m-%d").to_string()),
        "finish_shift_working_days": (c.finish_shift * 10.0).round() / 10.0,
        "people_added": c.people_added,
        "people_removed": c.people_removed,
        "tasks": c.tasks.iter().map(|t| {
            let (kind, fields) = match &t.kind {
                TaskChangeKind::Added => ("added", vec![]),
                TaskChangeKind::Removed => ("removed", vec![]),
                TaskChangeKind::Changed(f) => ("changed", f.iter().map(|f| json!({"field": f.label, "before": f.before, "after": f.after})).collect()),
            };
            json!({"uid": t.uid, "name": t.name, "change": kind, "fields": fields, "finish_shift_working_days": (t.finish_shift * 10.0).round() / 10.0})
        }).collect::<Vec<_>>(),
    })
}

pub fn comparison_text(c: &Comparison) -> String {
    let mut s = format!("{}\n", c.headline());
    if let (Some(a), Some(b)) = (c.finish_before, c.finish_after) {
        s.push_str(&format!(
            "Finish: {} → {}\n",
            a.format("%a %-d %b %Y"),
            b.format("%a %-d %b %Y")
        ));
    }
    for t in &c.tasks {
        match &t.kind {
            TaskChangeKind::Added => s.push_str(&format!("+ {}\n", t.name)),
            TaskChangeKind::Removed => s.push_str(&format!("- {}\n", t.name)),
            TaskChangeKind::Changed(f) => {
                if f.is_empty() && t.summary {
                    continue;
                }
                s.push_str(&format!("~ {}", t.name));
                if t.finish_shift.abs() >= 0.05 {
                    s.push_str(&format!(
                        "  (finishes {})",
                        crate::diff::shift_words(t.finish_shift)
                    ));
                }
                s.push('\n');
                for x in f {
                    s.push_str(&format!(
                        "    {}: {} → {}\n",
                        x.label,
                        x.before,
                        x.after
                    ));
                }
            }
        }
    }
    for n in &c.people_added {
        s.push_str(&format!("+ person {n}\n"));
    }
    for n in &c.people_removed {
        s.push_str(&format!("- person {n}\n"));
    }
    s
}

pub fn forecast_json(f: &forecast::Forecast) -> Value {
    let d = |x: chrono::NaiveDateTime| x.format("%Y-%m-%d").to_string();
    json!({
        "runs": f.runs,
        "planned_finish": d(f.planned),
        "chance_on_planned_finish": (f.chance_on_plan() * 1000.0).round() / 1000.0,
        "p50": d(f.percentile(50.0)),
        "p80": d(f.percentile(80.0)),
        "p95": d(f.percentile(95.0)),
        "tasks_with_own_range": f.with_range,
        "open_tasks": f.open_tasks,
        "risk_drivers": f.drivers.iter().map(|x| json!({"uid": x.uid, "name": x.name, "critical_share": (x.critical * 100.0).round() / 100.0, "best_days": x.best_days, "worst_days": x.worst_days, "impact": (x.impact * 100.0).round() / 100.0})).collect::<Vec<_>>(),
        "deadlines": f.deadlines.iter().map(|x| json!({"uid": x.uid, "name": x.name, "deadline": d(x.deadline), "chance": (x.chance * 1000.0).round() / 1000.0})).collect::<Vec<_>>(),
    })
}

pub fn forecast_text(f: &forecast::Forecast) -> String {
    let d = |x: chrono::NaiveDateTime| x.format("%a %-d %b %Y").to_string();
    let mut s = format!(
        "Planned finish {}: {}\n50% sure by {}\n80% sure by {}\n95% sure by {}\n({} runs; {} of {} open tasks have their own best/worst case)\n",
        d(f.planned),
        forecast::odds_words(f.chance_on_plan()),
        d(f.percentile(50.0)),
        d(f.percentile(80.0)),
        d(f.percentile(95.0)),
        f.runs,
        f.with_range,
        f.open_tasks
    );
    if !f.drivers.is_empty() {
        s.push_str("\nWhat drives the risk:\n");
        for x in &f.drivers {
            s.push_str(&format!(
                "  {} — on the critical path in {:.0}% of runs, {:.1}–{:.1} days\n",
                x.name,
                x.critical * 100.0,
                x.best_days,
                x.worst_days
            ));
        }
    }
    if !f.deadlines.is_empty() {
        s.push_str("\nDeadlines:\n");
        for x in &f.deadlines {
            s.push_str(&format!(
                "  {} by {}: {}\n",
                x.name,
                x.deadline.format("%-d %b"),
                forecast::odds_words(x.chance)
            ));
        }
    }
    s
}

pub fn parse_spread(s: Option<&str>) -> Spread {
    match s.map(|s| s.to_lowercase()).as_deref() {
        Some("exact") | Some("none") => Spread::Exact,
        Some("lots") | Some("high") | Some("a lot") => Spread::Lots,
        _ => Spread::Some,
    }
}

/// A task by "12" (its ID, the row number), "uid:34", or its name (exact, then a unique
/// part of it, ignoring case).
pub fn find_task(p: &Project, spec: &str) -> Result<usize, String> {
    let s = spec.trim();
    if let Some(u) = s
        .strip_prefix("uid:")
        .and_then(|u| u.trim().parse::<u32>().ok())
    {
        return p.index_of_uid(u).ok_or(format!("No task has UID {u}"));
    }
    if let Ok(n) = s.trim_start_matches('#').parse::<usize>() {
        if n >= 1 && n <= p.tasks.len() {
            return Ok(n - 1);
        }
        return Err(format!(
            "There's no task {n} (the plan has {} tasks)",
            p.tasks.len()
        ));
    }
    let low = s.to_lowercase();
    let exact: Vec<usize> = (0..p.tasks.len())
        .filter(|&i| p.tasks[i].name.trim().to_lowercase() == low)
        .collect();
    if exact.len() == 1 {
        return Ok(exact[0]);
    }
    let part: Vec<usize> = (0..p.tasks.len())
        .filter(|&i| p.tasks[i].name.to_lowercase().contains(&low))
        .collect();
    match part.len() {
        1 => Ok(part[0]),
        0 => Err(format!("No task is called \"{s}\"")),
        _ => Err(format!(
            "\"{s}\" matches {} tasks: {}. Use the ID instead.",
            part.len(),
            part.iter()
                .take(6)
                .map(|&i| format!("{} ({})", p.tasks[i].name, i + 1))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Change fields of task `i`; returns what was done, in words.
pub fn set_fields(
    p: &mut Project,
    i: usize,
    fields: &[(String, String)],
) -> Result<Vec<String>, String> {
    let mut said = vec![];
    for (k, v) in fields {
        let v = v.trim();
        match k.to_lowercase().replace(['_', ' ', '-'], "").as_str() {
            "name" => {
                p.tasks[i].name = v.to_string();
                said.push(format!("renamed to \"{v}\""));
            }
            "duration" | "length" => {
                let d = p
                    .parse_dur(v)
                    .ok_or(format!("\"{v}\" isn't a duration (try 3d, 2w, 4h)"))?;
                p.set_duration(i, d);
                said.push(format!("duration {}", p.fmt_dur(d)));
            }
            "percent" | "percentcomplete" | "progress" | "%" => {
                let n: f64 = v
                    .trim_end_matches('%')
                    .trim()
                    .parse()
                    .map_err(|_| format!("\"{v}\" isn't a percentage"))?;
                p.set_percent(i, n.clamp(0.0, 100.0).round() as u8);
                said.push(format!("{}% complete", n.clamp(0.0, 100.0).round()));
            }
            "start" => {
                let d = parse_day(v)?;
                let dt = p.task_calendar(&p.tasks[i]).day_start(d);
                p.set_start(i, dt);
                said.push(format!("starts {}", d.format("%-d %b %Y")));
            }
            "deadline" => {
                if v.is_empty() || v == "none" {
                    p.tasks[i].deadline = None;
                    said.push("no deadline".into());
                } else {
                    let d = parse_day(v)?;
                    p.tasks[i].deadline = Some(p.task_calendar(&p.tasks[i]).day_end(d));
                    said.push(format!("deadline {}", d.format("%-d %b %Y")));
                }
            }
            "notes" | "note" => {
                p.tasks[i].notes = v.replace("\\n", "\n");
                said.push("notes updated".into());
            }
            "people" | "resources" | "resourcenames" | "who" => {
                p.set_resource_names(i, v);
                said.push(format!(
                    "people: {}",
                    if v.is_empty() { "nobody" } else { v }
                ));
            }
            "after" | "predecessors" | "comesafter" => {
                let mut links = vec![];
                for part in v
                    .split([',', ';'])
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                {
                    let k = find_task(p, part)?;
                    let (pu, su) = (p.tasks[k].uid, p.tasks[i].uid);
                    if pu == su || p.creates_cycle(pu, su) {
                        return Err(format!(
                            "\"{}\" can't come after \"{}\": the links would go round in a circle",
                            p.tasks[i].name, p.tasks[k].name
                        ));
                    }
                    links.push(Link {
                        pred: pu,
                        kind: LinkType::FS,
                        lag: 0,
                    });
                }
                p.tasks[i].preds = links;
                said.push(format!(
                    "comes after: {}",
                    if v.is_empty() { "nothing" } else { v }
                ));
            }
            // (the key has lost its _ - and spaces: "best_case" is "bestcase" here)
            key @ ("best" | "bestcase" | "optimistic" | "worst" | "worstcase" | "pessimistic") => {
                let best = matches!(key, "best" | "bestcase" | "optimistic");
                let days: Option<f64> = if v.is_empty() || v == "none" {
                    None
                } else {
                    Some(match p.parse_dur(v) {
                        Some(m) if v.chars().any(|c| c.is_alphabetic()) => {
                            m as f64 / p.minutes_per_day.max(1) as f64
                        }
                        _ => v
                            .replace(',', ".")
                            .parse::<f64>()
                            .map_err(|_| format!("\"{v}\" isn't a number of days"))?,
                    })
                };
                let (b, w) = forecast::ensure_fields(p)?;
                let k2 = if best { b } else { w };
                p.set_custom_value(i, k2, days.map(fmt_custom_number).unwrap_or_default());
                said.push(format!(
                    "{} case {}",
                    if best { "best" } else { "worst" },
                    days.map(|d| format!("{} days", fmt_custom_number(d)))
                        .unwrap_or_else(|| "cleared".into())
                ));
            }
            other => {
                // a custom column by its name
                if let Some(c) = p.custom_fields.iter().position(|c| {
                    c.name.eq_ignore_ascii_case(k) || c.field.eq_ignore_ascii_case(other)
                }) {
                    let value = p.custom_input(c, v).map_err(|why| format!("{}: {why}", p.custom_fields[c].name))?;
                    said.push(format!("{} = {value}", p.custom_fields[c].name));
                    p.set_custom_value(i, c, value);
                } else {
                    return Err(format!("Unknown field \"{k}\". Fields: name, duration, percent, start, deadline, notes, people, after, best, worst, or a custom column's name"));
                }
            }
        }
    }
    p.schedule();
    if p.cycle_warning {
        return Err("That would make the links go round in a circle".into());
    }
    Ok(said)
}

fn parse_day(v: &str) -> Result<NaiveDate, String> {
    let today = Local::now().date_naive();
    NaiveDate::parse_from_str(v, "%Y-%m-%d")
        .ok()
        .or_else(|| parse_date(v))
        .or_else(|| {
            crate::easy::parse_quick_add(&Project::new_blank(today), &format!("x {v}"), today, None)
                .start
        })
        .ok_or(format!("\"{v}\" isn't a date (use 2026-03-14)"))
}

/// Add a task typed as a sentence ("Bake cake 2 days after Buy flour @Sam") at the end of the
/// plan, or under/after another task. Returns its row and what was understood.
pub fn add_task(
    p: &mut Project,
    sentence: &str,
    under: Option<usize>,
) -> Result<(usize, String), String> {
    let today = Local::now().date_naive();
    let at = match under {
        Some(k) => p.subtree_end(k),
        None => p.tasks.len(),
    };
    let q = crate::easy::parse_quick_add(p, sentence, today, None);
    let name = if q.name.trim().is_empty() {
        sentence.trim().to_string()
    } else {
        q.name.clone()
    };
    if name.is_empty() {
        return Err("The task needs a name".into());
    }
    let uid = p.alloc_uid();
    let mut t = Task::new(uid, &name, p.minutes_per_day);
    t.level = match under {
        Some(k) => p.tasks[k].level + 1,
        None => p
            .tasks
            .last()
            .map(|x| x.level.clamp(1, 2))
            .filter(|_| {
                p.tasks.first().is_some_and(|f| f.level == 1)
                    && p.tasks.len() > 1
                    && p.tasks.iter().filter(|x| x.level == 1).count() == 1
            })
            .unwrap_or(1),
    };
    // rows the sentence refers to don't move: the new task goes after them
    p.tasks.insert(at, t);
    let q = crate::easy::parse_quick_add(p, sentence, today, Some(at));
    let said = crate::easy::apply_quick_add(p, at, &q, today).unwrap_or_default();
    p.normalize_levels();
    p.schedule();
    Ok((at, said))
}

// ---- commands ----

fn info(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(&pos, 1, "info <file> [--json]")?;
    let p = open(Path::new(&pos[0]))?;
    let v = info_json(&p);
    if flag(args, "--json") {
        return Ok(serde_json::to_string_pretty(&v).unwrap_or_default());
    }
    let r = Report::build(&p, None, Local::now().date_naive(), None);
    Ok(r.text())
}

fn tasks(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(&pos, 1, "tasks <file> [--json]")?;
    let p = open(Path::new(&pos[0]))?;
    if flag(args, "--json") {
        let v: Vec<Value> = (0..p.tasks.len()).map(|i| task_json(&p, i)).collect();
        return Ok(serde_json::to_string_pretty(&v).unwrap_or_default());
    }
    let mut s = String::new();
    for (i, t) in p.tasks.iter().enumerate() {
        s.push_str(&format!(
            "{:>4}  {:<44} {:>9}  {} → {}  {:>3}%  {}\n",
            i + 1,
            format!(
                "{}{}",
                "  ".repeat(t.level.saturating_sub(1) as usize),
                t.name
            )
            .chars()
            .take(44)
            .collect::<String>(),
            p.fmt_dur(t.duration),
            t.start.format("%Y-%m-%d"),
            t.finish.format("%Y-%m-%d"),
            t.percent,
            p.resource_names(t)
        ));
    }
    Ok(s)
}

fn convert(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(&pos, 2, "convert <in> <out>")?;
    let src = Path::new(&pos[0]);
    let p = open(src)?;
    save(&p, Path::new(&pos[1]), Some((src, &p)))
}

fn share_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(&pos, 1, "share <file>")?;
    let mut p = open(Path::new(&pos[0]))?;
    p.schedule();
    crate::share::link(&p, crate::share::WEB_APP).map(|l| l + "\n")
}

fn diff_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(&pos, 2, "diff <older> <newer> [--json]")?;
    let (a, b) = (open(Path::new(&pos[0]))?, open(Path::new(&pos[1]))?);
    let c = compare(&a, &b);
    if flag(args, "--json") {
        return Ok(serde_json::to_string_pretty(&comparison_json(&c)).unwrap_or_default());
    }
    Ok(comparison_text(&c))
}

fn merge(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(&pos, 3, "merge <base> <mine> <theirs> -o <out> [--theirs]")?;
    let out =
        opt(args, &["-o", "--out"]).ok_or("say where to save the merged plan with -o <file>")?;
    let (base, mine_path) = (open(Path::new(&pos[0]))?, Path::new(&pos[1]));
    let (mine, theirs) = (open(mine_path)?, open(Path::new(&pos[2]))?);
    let mut plan = crate::diff::plan_merge(Some(&base), &mine, &theirs);
    let theirs_wins = flag(args, "--theirs");
    let mut s = String::new();
    for it in plan.items.iter_mut() {
        if matches!(
            it.kind,
            crate::diff::ItemKind::Conflict | crate::diff::ItemKind::RemoveConflict
        ) {
            it.take = theirs_wins;
            s.push_str(&format!(
                "conflict: {} — {} (kept {})\n",
                it.task,
                it.describe(),
                if theirs_wins { "theirs" } else { "yours" }
            ));
        }
    }
    let taken = plan.items.iter().filter(|i| i.take).count();
    let merged = crate::diff::apply_merge(&mine, &plan);
    s.push_str(&format!(
        "Took {taken} change{} from their copy; {} conflict{}.\n",
        if taken == 1 { "" } else { "s" },
        plan.conflicts(),
        if plan.conflicts() == 1 { "" } else { "s" }
    ));
    s.push_str(&save(&merged, Path::new(&out), Some((mine_path, &mine)))?);
    Ok(s)
}

fn forecast_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(
        &pos,
        1,
        "forecast <file> [--runs N] [--spread exact|some|lots] [--json]",
    )?;
    let p = open(Path::new(&pos[0]))?;
    let runs = opt(args, &["--runs"])
        .and_then(|s| s.parse().ok())
        .unwrap_or(forecast::RUNS)
        .clamp(10, 100_000);
    let f = forecast::run(
        &p,
        runs,
        parse_spread(opt(args, &["--spread"]).as_deref()),
        |_| true,
    );
    if flag(args, "--json") {
        return Ok(serde_json::to_string_pretty(&forecast_json(&f)).unwrap_or_default());
    }
    Ok(forecast_text(&f))
}

/// The goal of a rescue: `task` (a task spec) by `by` (a date); without a date, the task's
/// deadline, or the plan's default goal.
pub fn rescue_goal(p: &Project, task: Option<&str>, by: Option<&str>) -> Result<recovery::Goal, String> {
    let task = match task {
        Some(t) => Some(find_task(p, t)?),
        None => None,
    };
    let by = match by {
        Some(b) => Some(parse_date(b).ok_or(format!("I can't read the date \"{b}\""))?),
        None => None,
    };
    Ok(match (task, by) {
        (Some(i), Some(d)) => recovery::Goal::task_by(p.tasks[i].uid, p.task_calendar(&p.tasks[i]).day_end(d)),
        (Some(i), None) => {
            let dl = p.tasks[i].deadline.ok_or(format!("\"{}\" has no deadline; give a date with --by", p.tasks[i].name))?;
            recovery::Goal::task_by(p.tasks[i].uid, dl)
        }
        (None, Some(d)) => recovery::Goal::project_by(p, d),
        (None, None) => recovery::default_goal(p),
    }
    .as_of(Local::now().date_naive()))
}

/// Which option "A", "b" or "2" means.
pub fn option_index(spec: &str, n: usize) -> Result<usize, String> {
    let s = spec.trim();
    let k = match s.parse::<usize>() {
        Ok(k) if k >= 1 => k - 1,
        _ => match s.chars().next() {
            Some(c) if c.is_ascii_alphabetic() && s.len() == 1 => (c.to_ascii_uppercase() as u8 - b'A') as usize,
            _ => usize::MAX,
        },
    };
    if k < n {
        Ok(k)
    } else {
        Err(format!("There's no option {s} (there {} {n})", if n == 1 { "is" } else { "are" }))
    }
}

pub fn rescue_json(r: &recovery::Rescue, p: &Project) -> Value {
    let d = |x: chrono::NaiveDateTime| x.format("%Y-%m-%d").to_string();
    let pct = |o: Option<f64>| o.map(|c| (c * 1000.0).round() / 1000.0);
    json!({
        "goal": r.goal_name,
        "needed_by": d(r.goal.by),
        "done": d(r.finish),
        "late_working_days": r.late_days,
        "chance": pct(r.odds),
        "overdue_tasks": r.overdue,
        "note": recovery::overdue_note(r.overdue),
        "searched_part": recovery::cut_short_note(r),
        "held_back": r.held_back.iter().map(|(c, n)| json!({"would": c.why, "such_as": (!c.which.is_empty()).then(|| c.which.clone()), "changes": n})).collect::<Vec<_>>(),
        "options": r.fixes.iter().enumerate().map(|(k, f)| json!({
            "option": ((b'A' + k as u8) as char).to_string(),
            "title": f.title,
            "done": d(f.finish),
            "on_time": f.meets(),
            "late_working_days": f.late_days,
            "working_days_sooner": f.gain_days,
            "chance": pct(f.odds),
            "extra_cost": (f.extra_cost * 100.0).round() / 100.0,
            "currency": p.currency,
            "changes": f.steps.iter().map(|s| json!({"do": s.what, "watch_out": s.watch, "working_days_sooner": s.gain_days, "needed_because": (!s.needed.is_empty()).then(|| format!("without it, the other changes would {}", s.needed))})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn rescue_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    let usage = "rescue <file> [--by DATE] [--task T] [--apply A -o out] [--json]";
    need(&pos, 1, usage)?;
    let path = Path::new(&pos[0]);
    let p = open(path)?;
    let goal = rescue_goal(&p, opt(args, &["--task"]).as_deref(), opt(args, &["--by"]).as_deref())?;
    let mut r = recovery::find(&p, &goal);
    recovery::add_odds(&p, &mut r, recovery::ODDS_RUNS, |_| {});
    if let Some(a) = opt(args, &["--apply"]) {
        let k = option_index(&a, r.fixes.len())?;
        let out = opt(args, &["-o", "--out"]).map(PathBuf::from).unwrap_or_else(|| path.to_path_buf());
        let mut q = p.clone();
        recovery::apply_all(&mut q, &r.fixes[k].moves());
        q.schedule();
        let note = save(&q, &out, Some((path, &p)))?;
        return Ok(format!(
            "Made option {}'s changes: {} is now done {}.\n{note}",
            (b'A' + k as u8) as char,
            r.goal_name,
            r.goal.finish_in(&q).format("%a %-d %b %Y")
        ));
    }
    if flag(args, "--json") {
        return Ok(serde_json::to_string_pretty(&rescue_json(&r, &p)).unwrap_or_default());
    }
    Ok(recovery::text(&r, &p))
}

/// Build the report for a plan file: since an older file when given, else since the time
/// machine's version from about a week ago.
pub fn build_report(
    path: &Path,
    p: &Project,
    since: Option<&Path>,
    with_forecast: bool,
) -> Result<Report, String> {
    let today = Local::now().date_naive();
    let older: Option<(Project, String)> = match since {
        Some(s) => Some((
            open(s)?,
            s.file_name()
                .map(|n| format!("\"{}\"", n.to_string_lossy()))
                .unwrap_or_default(),
        )),
        None => week_ago(path),
    };
    let fc = with_forecast.then(|| forecast::run(p, forecast::RUNS, Spread::Some, |_| true));
    Ok(Report::build(
        p,
        older.as_ref().map(|(o, l)| (o, l.clone())),
        today,
        fc.as_ref(),
    ))
}

/// The time machine's version of `path` from about a week ago, and how to call it.
pub fn week_ago(path: &Path) -> Option<(Project, String)> {
    let at = Local::now().naive_local() - chrono::Duration::days(6);
    // a week ago, or else the oldest version kept, as long as it's from before today
    let today = Local::now().date_naive();
    let v = crate::history::version_before(path, at)
        .or_else(|| crate::history::list(path).into_iter().next())
        .filter(|v| v.saved.date() < today)?;
    let p = crate::history::load(path, &v.id).ok()?;
    let label = match (today - v.saved.date()).num_days() {
        1 => "yesterday".to_string(),
        _ => crate::easy::friendly_date(v.saved.date(), today),
    };
    Some((p, label))
}

fn report_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(
        &pos,
        1,
        "report <file> [-o report.pdf|report.txt] [--since <older file>]",
    )?;
    let path = PathBuf::from(&pos[0]);
    let p = open(&path)?;
    let since = opt(args, &["--since"]).map(PathBuf::from);
    let r = build_report(&path, &p, since.as_deref(), !flag(args, "--no-forecast"))?;
    match opt(args, &["-o", "--out"]) {
        Some(o) if o.to_lowercase().ends_with(".pdf") => {
            std::fs::write(&o, r.pdf()).map_err(|e| format!("Couldn't write {o}: {e}"))?;
            Ok(format!("Wrote {o}"))
        }
        Some(o) => {
            std::fs::write(&o, r.text()).map_err(|e| format!("Couldn't write {o}: {e}"))?;
            Ok(format!("Wrote {o}"))
        }
        None => Ok(r.text()),
    }
}

fn set_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(&pos, 3, "set <file> <task> field=value... [-o out]")?;
    let path = PathBuf::from(&pos[0]);
    let base = open(&path)?;
    let mut p = base.clone();
    let i = find_task(&p, &pos[1])?;
    let fields: Vec<(String, String)> = pos[2..]
        .iter()
        .map(|a| {
            a.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .ok_or(format!("\"{a}\" should be field=value"))
        })
        .collect::<Result<_, _>>()?;
    let said = set_fields(&mut p, i, &fields)?;
    let out = opt(args, &["-o", "--out"])
        .map(PathBuf::from)
        .unwrap_or_else(|| path.clone());
    let saved = save(&p, &out, Some((&path, &base)))?;
    Ok(format!("{}: {}\n{saved}", p.tasks[i].name, said.join(", ")))
}

fn add_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args);
    need(&pos, 2, "add <file> \"<sentence>\" [-o out]")?;
    let path = PathBuf::from(&pos[0]);
    let base = open(&path)?;
    let mut p = base.clone();
    let (i, said) = add_task(&mut p, &pos[1], None)?;
    let out = opt(args, &["-o", "--out"])
        .map(PathBuf::from)
        .unwrap_or_else(|| path.clone());
    let saved = save(&p, &out, Some((&path, &base)))?;
    Ok(format!(
        "Added \"{}\" as task {}{}\n{saved}",
        p.tasks[i].name,
        i + 1,
        if said.is_empty() {
            String::new()
        } else {
            format!(": {said}")
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_becomes_a_linked_task() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let prev = p.tasks.iter().find(|t| !t.summary).unwrap().name.clone();
        let (i, said) = add_task(
            &mut p,
            &format!("Write summary 3 days after {prev} @Robin"),
            None,
        )
        .unwrap();
        assert_eq!(p.tasks[i].name, "Write summary");
        assert_eq!(p.tasks[i].duration, 3 * p.minutes_per_day);
        assert!(p.resource_names(&p.tasks[i]).contains("Robin"));
        assert!(said.contains("after"), "{said}");
    }

    #[test]
    fn best_and_worst_case_take_any_spelling() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let i = p.tasks.iter().position(|t| !t.summary).unwrap();
        let said = set_fields(&mut p, i, &[("best_case".into(), "2".into()), ("Worst Case".into(), "5".into())]).unwrap();
        assert_eq!(said, ["best case 2 days", "worst case 5 days"]);
    }
}
