//! PlanDeck CLI and JSON/text helpers shared with the MCP server.

use crate::diff::{compare, Comparison, TaskChangeKind};
use crate::forecast::{self, Spread};
use crate::model::*;
use crate::recovery;
use crate::report::Report;
use chrono::{Local, NaiveDate};
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub const COMMANDS: &[&str] = &[
    "info", "tasks", "convert", "diff", "merge", "forecast", "rescue", "report", "set", "add", "share", "mcp", "help",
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

pub fn run(args: &[String]) -> i32 {
    let (cmd, rest) = (args.first().map(String::as_str).unwrap_or("help"), &args[1.min(args.len())..]);
    let r = match cmd {
        "info" => info(rest), "tasks" => tasks(rest), "convert" => convert(rest), "diff" => diff_cmd(rest),
        "merge" => merge(rest), "forecast" => forecast_cmd(rest), "rescue" => rescue_cmd(rest),
        "report" => report_cmd(rest), "set" => set_cmd(rest), "add" => add_cmd(rest),
        "share" => share_cmd(rest), "mcp" => crate::mcp::serve().map(|_| String::new()),
        _ => Ok(HELP.to_string()),
    };
    match r {
        Ok(out) => { if !out.is_empty() { print!("{out}"); if !out.ends_with('\n') { println!(); } } 0 }
        Err(e) => { eprintln!("plandeck {cmd}: {e}"); 1 }
    }
}

fn flag(args: &[String], name: &str) -> bool { args.iter().any(|a| a == name) }
fn opt(args: &[String], names: &[&str]) -> Option<String> {
    args.iter().position(|a| names.contains(&a.as_str())).and_then(|i| args.get(i + 1)).cloned()
}
fn positional(args: &[String]) -> Vec<String> {
    const WITH_VAL: &[&str] = &["-o", "--out", "--runs", "--spread", "--since", "--by", "--task", "--apply"];
    let (mut out, mut i) = (vec![], 0);
    while i < args.len() {
        if WITH_VAL.contains(&args[i].as_str()) { i += 2; continue; }
        if !args[i].starts_with("--") { out.push(args[i].clone()); }
        i += 1;
    }
    out
}
fn need(pos: &[String], n: usize, usage: &str) -> Result<(), String> {
    if pos.len() < n { Err(format!("usage: plandeck {usage}")) } else { Ok(()) }
}
fn round_n(v: f64, scale: f64) -> f64 { (v * scale).round() / scale }
fn emit(args: &[String], j: impl FnOnce() -> Value, t: impl FnOnce() -> String) -> Result<String, String> {
    Ok(if flag(args, "--json") { serde_json::to_string_pretty(&j()).unwrap_or_default() } else { t() })
}

pub(crate) fn is_mpp(p: &Path) -> bool { p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mpp") || e.eq_ignore_ascii_case("mpt")) }
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) { (Ok(x), Ok(y)) => x == y, _ => a == b }
}

pub fn open(path: &Path) -> Result<Project, String> {
    let mut p = crate::files::open_any(path)?;
    if p.name.is_empty() { p.name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(); }
    p.schedule();
    Ok(p)
}

pub fn save(p: &Project, out: &Path, from: Option<(&Path, &Project)>) -> Result<String, String> { save_checked(p, out, from, None) }

pub fn save_checked(p: &Project, out: &Path, from: Option<(&Path, &Project)>, print: Option<u64>) -> Result<String, String> {
    let ext = out.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut note = String::new();
    if is_mpp(out) && out.exists() && from.is_some_and(|(src, _)| same_file(src, out)) {
        let stem = out.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let backup = out.with_file_name(format!("{stem} (backup).{ext}"));
        if !backup.exists() && std::fs::copy(out, &backup).is_ok() {
            note = format!("; the original was kept as \"{}\"", backup.file_name().unwrap_or_default().to_string_lossy());
        }
    }
    let mpp_base = from.filter(|(src, _)| is_mpp(src)).map(|(src, b)| (src, b, print));
    let what = crate::files::save_any(p, out, mpp_base)?;
    let _ = crate::history::record(out, p);
    Ok(format!("Saved {} ({what}{note})", out.display()))
}

pub(crate) fn task_json_with(p: &Project, i: usize, wbs: &[String]) -> Value {
    let (t, mpd) = (&p.tasks[i], p.minutes_per_day.max(1) as f64);
    let mut v = json!({
        "id": i + 1, "uid": t.uid, "wbs": wbs.get(i), "name": t.name, "level": t.level,
        "summary": t.summary, "milestone": t.is_milestone(), "duration": p.fmt_dur(t.duration),
        "duration_days": t.duration as f64 / mpd,
        "start": t.start.format("%Y-%m-%d %H:%M").to_string(),
        "finish": t.finish.format("%Y-%m-%d %H:%M").to_string(),
        "percent_complete": t.percent, "people": p.resource_names(t),
        "after": t.preds.iter().filter_map(|l| p.index_of_uid(l.pred)).map(|k| json!({"id": k + 1, "name": p.tasks[k].name})).collect::<Vec<_>>(),
        "critical": t.critical, "slack_days": t.slack as f64 / mpd,
    });
    if let Some(d) = t.deadline { v["deadline"] = json!(d.format("%Y-%m-%d").to_string()); }
    if !t.notes.trim().is_empty() { v["notes"] = json!(t.notes); }
    if let Some((b, _, w)) = forecast::range_of(p, i) { v["best_case_days"] = json!(b as f64 / mpd); v["worst_case_days"] = json!(w as f64 / mpd); }
    for (k, c) in p.custom_fields.iter().enumerate() {
        let val = p.custom_value(i, k);
        if !val.is_empty() && !c.name.starts_with("Best case") && !c.name.starts_with("Worst case") { v["custom"][&c.name] = json!(val); }
    }
    v
}

pub fn task_json(p: &Project, i: usize) -> Value { task_json_with(p, i, &p.wbs_numbers()) }

pub fn info_json(p: &Project) -> Value {
    let r = Report::build(p, None, Local::now().date_naive(), None);
    json!({
        "name": p.name, "manager": p.manager,
        "start": p.start_moment().format("%Y-%m-%d").to_string(), "finish": r.finish.format("%Y-%m-%d").to_string(),
        "tasks": r.total, "done": r.done, "percent_complete": round_n(r.percent, 10.0), "health": r.health.label(),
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
        "finish_shift_working_days": round_n(c.finish_shift, 10.0),
        "people_added": c.people_added, "people_removed": c.people_removed,
        "tasks": c.tasks.iter().map(|t| {
            let (kind, fields) = match &t.kind {
                TaskChangeKind::Added => ("added", vec![]),
                TaskChangeKind::Removed => ("removed", vec![]),
                TaskChangeKind::Changed(f) => ("changed", f.iter().map(|f| json!({"field": f.label, "before": f.before, "after": f.after})).collect()),
            };
            json!({"uid": t.uid, "name": t.name, "change": kind, "fields": fields, "finish_shift_working_days": round_n(t.finish_shift, 10.0)})
        }).collect::<Vec<_>>(),
    })
}

pub fn comparison_text(c: &Comparison) -> String {
    let mut s = format!("{}\n", c.headline());
    if let (Some(a), Some(b)) = (c.finish_before, c.finish_after) {
        let _ = writeln!(s, "Finish: {} → {}", a.format("%a %-d %b %Y"), b.format("%a %-d %b %Y"));
    }
    for t in &c.tasks {
        match &t.kind {
            TaskChangeKind::Added => { let _ = writeln!(s, "+ {}", t.name); }
            TaskChangeKind::Removed => { let _ = writeln!(s, "- {}", t.name); }
            TaskChangeKind::Changed(f) if !f.is_empty() || !t.summary => {
                let _ = write!(s, "~ {}", t.name);
                if t.finish_shift.abs() >= 0.05 { let _ = write!(s, "  (finishes {})", crate::diff::shift_words(t.finish_shift)); }
                s.push('\n');
                for x in f { let _ = writeln!(s, "    {}: {} → {}", x.label, x.before, x.after); }
            }
            TaskChangeKind::Changed(_) => {}
        }
    }
    for n in &c.people_added { let _ = writeln!(s, "+ person {n}"); }
    for n in &c.people_removed { let _ = writeln!(s, "- person {n}"); }
    s
}

pub fn forecast_json(f: &forecast::Forecast) -> Value {
    let d = |x: chrono::NaiveDateTime| x.format("%Y-%m-%d").to_string();
    json!({
        "runs": f.runs, "planned_finish": d(f.planned), "chance_on_planned_finish": round_n(f.chance_on_plan(), 1000.0),
        "p50": d(f.percentile(50.0)), "p80": d(f.percentile(80.0)), "p95": d(f.percentile(95.0)),
        "tasks_with_own_range": f.with_range, "open_tasks": f.open_tasks,
        "risk_drivers": f.drivers.iter().map(|x| json!({"uid": x.uid, "name": x.name, "critical_share": round_n(x.critical, 100.0), "best_days": x.best_days, "worst_days": x.worst_days, "impact": round_n(x.impact, 100.0)})).collect::<Vec<_>>(),
        "deadlines": f.deadlines.iter().map(|x| json!({"uid": x.uid, "name": x.name, "deadline": d(x.deadline), "chance": round_n(x.chance, 1000.0)})).collect::<Vec<_>>(),
    })
}

pub fn forecast_text(f: &forecast::Forecast) -> String {
    let d = |x: chrono::NaiveDateTime| x.format("%a %-d %b %Y").to_string();
    let mut s = format!(
        "Planned finish {}: {}\n50% sure by {}\n80% sure by {}\n95% sure by {}\n({} runs; {} of {} open tasks have their own best/worst case)\n",
        d(f.planned), forecast::odds_words(f.chance_on_plan()), d(f.percentile(50.0)), d(f.percentile(80.0)), d(f.percentile(95.0)),
        f.runs, f.with_range, f.open_tasks
    );
    if !f.drivers.is_empty() {
        s.push_str("\nWhat drives the risk:\n");
        for x in &f.drivers { let _ = writeln!(s, "  {} — on the critical path in {:.0}% of runs, {:.1}–{:.1} days", x.name, x.critical * 100.0, x.best_days, x.worst_days); }
    }
    if !f.deadlines.is_empty() {
        s.push_str("\nDeadlines:\n");
        for x in &f.deadlines { let _ = writeln!(s, "  {} by {}: {}", x.name, x.deadline.format("%-d %b"), forecast::odds_words(x.chance)); }
    }
    s
}

pub fn parse_spread(s: Option<&str>) -> Spread {
    match s.map(str::to_lowercase).as_deref() {
        Some("exact" | "none") => Spread::Exact,
        Some("lots" | "high" | "a lot") => Spread::Lots,
        _ => Spread::Some,
    }
}

pub fn find_task(p: &Project, spec: &str) -> Result<usize, String> {
    let s = spec.trim();
    if let Some(u) = s.strip_prefix("uid:").and_then(|u| u.trim().parse::<u32>().ok()) {
        return p.index_of_uid(u).ok_or(format!("No task has UID {u}"));
    }
    if let Ok(n) = s.trim_start_matches('#').parse::<usize>() {
        return if n >= 1 && n <= p.tasks.len() { Ok(n - 1) } else { Err(format!("There's no task {n} (the plan has {} tasks)", p.tasks.len())) };
    }
    let low = s.to_lowercase();
    let exact: Vec<usize> = (0..p.tasks.len()).filter(|&i| p.tasks[i].name.trim().to_lowercase() == low).collect();
    if exact.len() == 1 { return Ok(exact[0]); }
    let part: Vec<usize> = (0..p.tasks.len()).filter(|&i| p.tasks[i].name.to_lowercase().contains(&low)).collect();
    match part.len() {
        1 => Ok(part[0]),
        0 => Err(format!("No task is called \"{s}\"")),
        n => Err(format!("\"{s}\" matches {n} tasks: {}. Use the ID instead.",
            part.iter().take(6).map(|&i| format!("{} ({})", p.tasks[i].name, i + 1)).collect::<Vec<_>>().join(", "))),
    }
}

pub fn set_fields(p: &mut Project, i: usize, fields: &[(String, String)]) -> Result<Vec<String>, String> {
    let mut said = vec![];
    for (k, v) in fields {
        let v = v.trim();
        match k.to_lowercase().replace(['_', ' ', '-'], "").as_str() {
            "name" => { p.tasks[i].name = v.to_string(); said.push(format!("renamed to \"{v}\"")); }
            "duration" | "length" => {
                let d = p.parse_dur(v).ok_or(format!("\"{v}\" isn't a duration (try 3d, 2w, 4h)"))?;
                p.set_duration(i, d);
                said.push(format!("duration {}", p.fmt_dur(d)));
            }
            "percent" | "percentcomplete" | "progress" | "%" => {
                let n: f64 = v.trim_end_matches('%').trim().parse().map_err(|_| format!("\"{v}\" isn't a percentage"))?;
                let r = n.clamp(0.0, 100.0).round();
                p.set_percent(i, r as u8);
                said.push(format!("{r}% complete"));
            }
            "start" => {
                let d = parse_day(v)?;
                let dt = p.task_calendar(&p.tasks[i]).day_start(d);
                p.set_start(i, dt);
                said.push(format!("starts {}", d.format("%-d %b %Y")));
            }
            "deadline" => if v.is_empty() || v == "none" {
                p.tasks[i].deadline = None;
                said.push("no deadline".into());
            } else {
                let d = parse_day(v)?;
                p.tasks[i].deadline = Some(p.task_calendar(&p.tasks[i]).day_end(d));
                said.push(format!("deadline {}", d.format("%-d %b %Y")));
            },
            "notes" | "note" => { p.tasks[i].notes = v.replace("\\n", "\n"); said.push("notes updated".into()); }
            "people" | "resources" | "resourcenames" | "who" => {
                p.set_resource_names(i, v);
                said.push(format!("people: {}", if v.is_empty() { "nobody" } else { v }));
            }
            "after" | "predecessors" | "comesafter" => {
                let mut links = vec![];
                for part in v.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
                    let k = find_task(p, part)?;
                    let (pu, su) = (p.tasks[k].uid, p.tasks[i].uid);
                    if pu == su || p.creates_cycle(pu, su) {
                        return Err(format!("\"{}\" can't come after \"{}\": the links would go round in a circle", p.tasks[i].name, p.tasks[k].name));
                    }
                    links.push(Link { pred: pu, kind: LinkType::FS, lag: 0 });
                }
                p.tasks[i].preds = links;
                said.push(format!("comes after: {}", if v.is_empty() { "nothing" } else { v }));
            }
            key @ ("best" | "bestcase" | "optimistic" | "worst" | "worstcase" | "pessimistic") => {
                let best = matches!(key, "best" | "bestcase" | "optimistic");
                let days = if v.is_empty() || v == "none" { None } else {
                    Some(match p.parse_dur(v) {
                        Some(m) if v.chars().any(char::is_alphabetic) => m as f64 / p.minutes_per_day.max(1) as f64,
                        _ => v.replace(',', ".").parse::<f64>().map_err(|_| format!("\"{v}\" isn't a number of days"))?,
                    })
                };
                let (b, w) = forecast::ensure_fields(p)?;
                p.set_custom_value(i, if best { b } else { w }, days.map(fmt_custom_number).unwrap_or_default());
                said.push(format!("{} case {}", if best { "best" } else { "worst" }, days.map_or_else(|| "cleared".into(), |d| format!("{} days", fmt_custom_number(d)))));
            }
            other => if let Some(c) = p.custom_fields.iter().position(|c| c.name.eq_ignore_ascii_case(k) || c.field.eq_ignore_ascii_case(other)) {
                let value = p.custom_input(c, v).map_err(|why| format!("{}: {why}", p.custom_fields[c].name))?;
                said.push(format!("{} = {value}", p.custom_fields[c].name));
                p.set_custom_value(i, c, value);
            } else {
                return Err(format!("Unknown field \"{k}\". Fields: name, duration, percent, start, deadline, notes, people, after, best, worst, or a custom column's name"));
            },
        }
    }
    p.schedule();
    if p.cycle_warning { return Err("That would make the links go round in a circle".into()); }
    Ok(said)
}

fn parse_day(v: &str) -> Result<NaiveDate, String> {
    let today = Local::now().date_naive();
    NaiveDate::parse_from_str(v, "%Y-%m-%d").ok().or_else(|| parse_date(v))
        .or_else(|| crate::easy::parse_quick_add(&Project::new_blank(today), &format!("x {v}"), today, None).start)
        .ok_or(format!("\"{v}\" isn't a date (use 2026-03-14)"))
}

pub fn add_task(p: &mut Project, sentence: &str, under: Option<usize>) -> Result<(usize, String), String> {
    let (today, at) = (Local::now().date_naive(), under.map_or(p.tasks.len(), |k| p.subtree_end(k)));
    let q = crate::easy::parse_quick_add(p, sentence, today, None);
    let name = if q.name.trim().is_empty() { sentence.trim() } else { &q.name };
    if name.is_empty() { return Err("The task needs a name".into()); }
    let uid = p.alloc_uid();
    let level = match under {
        Some(k) => p.tasks[k].level + 1,
        None => p.tasks.last().map(|x| x.level.clamp(1, 2))
            .filter(|_| p.tasks.first().is_some_and(|f| f.level == 1) && p.tasks.len() > 1 && p.tasks.iter().filter(|x| x.level == 1).count() == 1).unwrap_or(1),
    };
    p.tasks.insert(at, Task { level, ..Task::new(uid, name, p.minutes_per_day) });
    let q = crate::easy::parse_quick_add(p, sentence, today, Some(at));
    let said = crate::easy::apply_quick_add(p, at, &q, today).unwrap_or_default();
    p.normalize_levels(); p.schedule();
    Ok((at, said))
}

fn info(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 1, "info <file> [--json]")?;
    let p = open(Path::new(&pos[0]))?;
    emit(args, || info_json(&p), || Report::build(&p, None, Local::now().date_naive(), None).text())
}

fn tasks(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 1, "tasks <file> [--json]")?;
    let p = open(Path::new(&pos[0]))?;
    let wbs = p.wbs_numbers();
    emit(args, || Value::Array((0..p.tasks.len()).map(|i| task_json_with(&p, i, &wbs)).collect()), || {
        let mut s = String::new();
        for (i, t) in p.tasks.iter().enumerate() {
            let name: String = format!("{}{}", "  ".repeat(t.level.saturating_sub(1) as usize), t.name).chars().take(44).collect();
            let _ = writeln!(s, "{:>4}  {:<44} {:>9}  {} → {}  {:>3}%  {}", i + 1, name, p.fmt_dur(t.duration), t.start.format("%Y-%m-%d"), t.finish.format("%Y-%m-%d"), t.percent, p.resource_names(t));
        }
        s
    })
}

fn convert(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 2, "convert <in> <out>")?;
    let src = Path::new(&pos[0]);
    let p = open(src)?;
    save(&p, Path::new(&pos[1]), Some((src, &p)))
}

fn share_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 1, "share <file>")?;
    let mut p = open(Path::new(&pos[0]))?;
    p.schedule();
    crate::share::link(&p, crate::share::WEB_APP).map(|l| l + "\n")
}

fn diff_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 2, "diff <older> <newer> [--json]")?;
    let c = compare(&open(Path::new(&pos[0]))?, &open(Path::new(&pos[1]))?);
    emit(args, || comparison_json(&c), || comparison_text(&c))
}

fn merge(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 3, "merge <base> <mine> <theirs> -o <out> [--theirs]")?;
    let out = opt(args, &["-o", "--out"]).ok_or("say where to save the merged plan with -o <file>")?;
    let (base, mine_path) = (open(Path::new(&pos[0]))?, Path::new(&pos[1]));
    let (mine, theirs) = (open(mine_path)?, open(Path::new(&pos[2]))?);
    let mut plan = crate::diff::plan_merge(Some(&base), &mine, &theirs);
    let (theirs_wins, mut s) = (flag(args, "--theirs"), String::new());
    for it in &mut plan.items {
        if matches!(it.kind, crate::diff::ItemKind::Conflict | crate::diff::ItemKind::RemoveConflict) {
            it.take = theirs_wins;
            let _ = writeln!(s, "conflict: {} — {} (kept {})", it.task, it.describe(), if theirs_wins { "theirs" } else { "yours" });
        }
    }
    let (taken, conflicts) = (plan.items.iter().filter(|i| i.take).count(), plan.conflicts());
    let merged = crate::diff::apply_merge(&mine, &plan);
    let _ = writeln!(s, "Took {taken} change{} from their copy; {conflicts} conflict{}.", if taken == 1 { "" } else { "s" }, if conflicts == 1 { "" } else { "s" });
    s.push_str(&save(&merged, Path::new(&out), Some((mine_path, &mine)))?);
    Ok(s)
}

fn forecast_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 1, "forecast <file> [--runs N] [--spread exact|some|lots] [--json]")?;
    let p = open(Path::new(&pos[0]))?;
    let runs = opt(args, &["--runs"]).and_then(|s| s.parse().ok()).unwrap_or(forecast::RUNS).clamp(10, 100_000);
    let f = forecast::run(&p, runs, parse_spread(opt(args, &["--spread"]).as_deref()), |_| true);
    emit(args, || forecast_json(&f), || forecast_text(&f))
}

pub fn rescue_goal(p: &Project, task: Option<&str>, by: Option<&str>) -> Result<recovery::Goal, String> {
    let task = task.map(|t| find_task(p, t)).transpose()?;
    let by = by.map(|b| parse_date(b).ok_or(format!("I can't read the date \"{b}\""))).transpose()?;
    Ok(match (task, by) {
        (Some(i), Some(d)) => recovery::Goal::task_by(p.tasks[i].uid, p.task_calendar(&p.tasks[i]).day_end(d)),
        (Some(i), None) => recovery::Goal::task_by(p.tasks[i].uid, p.tasks[i].deadline.ok_or(format!("\"{}\" has no deadline; give a date with --by", p.tasks[i].name))?),
        (None, Some(d)) => recovery::Goal::project_by(p, d),
        (None, None) => recovery::default_goal(p),
    }.as_of(Local::now().date_naive()))
}

pub fn option_index(spec: &str, n: usize) -> Result<usize, String> {
    let s = spec.trim();
    let k = match s.parse::<usize>() {
        Ok(k) if k >= 1 => k - 1,
        _ => match s.chars().next() {
            Some(c) if c.is_ascii_alphabetic() && s.len() == 1 => (c.to_ascii_uppercase() as u8 - b'A') as usize,
            _ => usize::MAX,
        },
    };
    if k < n { Ok(k) } else { Err(format!("There's no option {s} (there {} {n})", if n == 1 { "is" } else { "are" })) }
}

pub fn rescue_json(r: &recovery::Rescue, p: &Project) -> Value {
    let d = |x: chrono::NaiveDateTime| x.format("%Y-%m-%d").to_string();
    let pct = |o: Option<f64>| o.map(|c| round_n(c, 1000.0));
    json!({
        "goal": r.goal_name, "needed_by": d(r.goal.by), "done": d(r.finish), "late_working_days": r.late_days,
        "chance": pct(r.odds), "overdue_tasks": r.overdue, "note": recovery::overdue_note(r.overdue),
        "searched_part": recovery::cut_short_note(r),
        "held_back": r.held_back.iter().map(|(c, n)| json!({"would": c.why, "such_as": (!c.which.is_empty()).then(|| c.which.clone()), "changes": n})).collect::<Vec<_>>(),
        "options": r.fixes.iter().enumerate().map(|(k, f)| json!({
            "option": ((b'A' + k as u8) as char).to_string(), "title": f.title, "done": d(f.finish), "on_time": f.meets(),
            "late_working_days": f.late_days, "working_days_sooner": f.gain_days, "chance": pct(f.odds),
            "extra_cost": round_n(f.extra_cost, 100.0), "currency": p.currency,
            "changes": f.steps.iter().map(|s| json!({"do": s.what, "watch_out": s.watch, "working_days_sooner": s.gain_days, "needed_because": (!s.needed.is_empty()).then(|| format!("without it, the other changes would {}", s.needed))})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn rescue_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 1, "rescue <file> [--by DATE] [--task T] [--apply A -o out] [--json]")?;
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
        return Ok(format!("Made option {}'s changes: {} is now done {}.\n{note}", (b'A' + k as u8) as char, r.goal_name, r.goal.finish_in(&q).format("%a %-d %b %Y")));
    }
    emit(args, || rescue_json(&r, &p), || recovery::text(&r, &p))
}

pub fn build_report(path: &Path, p: &Project, since: Option<&Path>, with_forecast: bool) -> Result<Report, String> {
    let today = Local::now().date_naive();
    let older = match since {
        Some(s) => Some((open(s)?, s.file_name().map(|n| format!("\"{}\"", n.to_string_lossy())).unwrap_or_default())),
        None => week_ago(path),
    };
    let fc = with_forecast.then(|| forecast::run(p, forecast::RUNS, Spread::Some, |_| true));
    Ok(Report::build(p, older.as_ref().map(|(o, l)| (o, l.clone())), today, fc.as_ref()))
}

pub fn week_ago(path: &Path) -> Option<(Project, String)> {
    let (today, at) = (Local::now().date_naive(), Local::now().naive_local() - chrono::Duration::days(6));
    let v = crate::history::version_before(path, at).or_else(|| crate::history::list(path).into_iter().next()).filter(|v| v.saved.date() < today)?;
    let p = crate::history::load(path, &v.id).ok()?;
    let label = if (today - v.saved.date()).num_days() == 1 { "yesterday".into() } else { crate::easy::friendly_date(v.saved.date(), today) };
    Some((p, label))
}

fn report_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 1, "report <file> [-o report.pdf|report.txt] [--since <older file>]")?;
    let path = PathBuf::from(&pos[0]);
    let r = build_report(&path, &open(&path)?, opt(args, &["--since"]).map(PathBuf::from).as_deref(), !flag(args, "--no-forecast"))?;
    match opt(args, &["-o", "--out"]) {
        Some(o) => {
            let bytes = if o.to_lowercase().ends_with(".pdf") { r.pdf() } else { r.text().into_bytes() };
            std::fs::write(&o, bytes).map_err(|e| format!("Couldn't write {o}: {e}"))?;
            Ok(format!("Wrote {o}"))
        }
        None => Ok(r.text()),
    }
}

fn edit_and_save(args: &[String], file: &str, f: impl FnOnce(&mut Project) -> Result<String, String>) -> Result<String, String> {
    let path = PathBuf::from(file);
    let base = open(&path)?;
    let mut p = base.clone();
    let msg = f(&mut p)?;
    let out = opt(args, &["-o", "--out"]).map(PathBuf::from).unwrap_or_else(|| path.clone());
    Ok(format!("{msg}\n{}", save(&p, &out, Some((&path, &base)))?))
}

fn set_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 3, "set <file> <task> field=value... [-o out]")?;
    let fields: Vec<_> = pos[2..].iter().map(|a| a.split_once('=').map(|(k, v)| (k.into(), v.into())).ok_or(format!("\"{a}\" should be field=value"))).collect::<Result<_, _>>()?;
    edit_and_save(args, &pos[0], |p| { let i = find_task(p, &pos[1])?; let said = set_fields(p, i, &fields)?; Ok(format!("{}: {}", p.tasks[i].name, said.join(", "))) })
}

fn add_cmd(args: &[String]) -> Result<String, String> {
    let pos = positional(args); need(&pos, 2, "add <file> \"<sentence>\" [-o out]")?;
    edit_and_save(args, &pos[0], |p| {
        let (i, said) = add_task(p, &pos[1], None)?;
        Ok(format!("Added \"{}\" as task {}{}", p.tasks[i].name, i + 1, if said.is_empty() { String::new() } else { format!(": {said}") }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_becomes_a_linked_task() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let prev = p.tasks.iter().find(|t| !t.summary).unwrap().name.clone();
        let (i, said) = add_task(&mut p, &format!("Write summary 3 days after {prev} @Robin"), None).unwrap();
        assert_eq!((p.tasks[i].name.as_str(), p.tasks[i].duration), ("Write summary", 3 * p.minutes_per_day));
        assert!(p.resource_names(&p.tasks[i]).contains("Robin") && said.contains("after"), "{said}");
    }

    #[test]
    fn best_and_worst_case_take_any_spelling() {
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let i = p.tasks.iter().position(|t| !t.summary).unwrap();
        assert_eq!(set_fields(&mut p, i, &[("best_case".into(), "2".into()), ("Worst Case".into(), "5".into())]).unwrap(), ["best case 2 days", "worst case 5 days"]);
    }
}
