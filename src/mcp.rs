//! `plandeck mcp`: a Model Context Protocol server over stdio, so AI assistants can read and
//! change Microsoft Project files through PlanDeck. Messages are JSON-RPC 2.0, one per line.
//!
//! Plans are opened on first use and kept in memory; changes are written only by `save_plan`,
//! which updates a .mpp file in place (keeping what PlanDeck doesn't show) or saves a copy.

use crate::cli;
use crate::model::Project;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const PROTOCOL: &str = "2025-06-18";
/// Protocol versions this server can speak; a client asking for another gets the newest.
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// An open plan: as it is now, and as it was read (for saving back into the .mpp file).
#[derive(Clone)]
struct Open {
    plan: Project,
    read: Project,
    changed: bool,
    /// When the file was last modified as it was read or saved here, to notice edits made
    /// elsewhere (in PlanDeck or Project) since.
    stamp: Option<std::time::SystemTime>,
    /// The file's `files::fingerprint` as it was read or saved here; it catches an edit made
    /// elsewhere within the same second, which `stamp` can miss.
    print: Option<u64>,
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[derive(Default)]
pub struct Server {
    plans: HashMap<PathBuf, Open>,
}

pub fn serve() -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let mut server = Server::default();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => server.handle_safely(&msg),
            Err(e) => Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("Parse error: {e}")}}),
            ),
        };
        if let Some(r) = reply {
            writeln!(out, "{}", serde_json::to_string(&r).unwrap_or_default())
                .map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": props, "required": required}})
}

fn path_prop() -> Value {
    json!({"type": "string", "description": "Path of the plan file (.mpp, .mpt, .xml, .mpx or .plandeck)"})
}

fn task_prop() -> Value {
    json!({"type": "string", "description": "The task: its ID (row number, e.g. \"12\"), \"uid:34\", or its name"})
}

pub fn tools() -> Value {
    json!([
        tool("open_plan", "Open a Microsoft Project (.mpp) or other plan file and describe it: dates, progress, health, people and what needs attention.", json!({"path": path_prop()}), &["path"]),
        tool("list_tasks", "List the plan's tasks with ID, UID, outline, dates, duration, % complete, people, links, critical path and slack. Optionally only tasks whose name contains `search`, or only unfinished ones.", json!({"path": path_prop(), "search": {"type": "string"}, "open_only": {"type": "boolean"}}), &["path"]),
        tool("get_task", "Everything about one task, including a plain-words explanation of what decides its dates.", json!({"path": path_prop(), "task": task_prop()}), &["path", "task"]),
        tool(
            "update_task",
            "Change a task. Fields (all optional, as text): name, duration (\"3d\", \"2w\", \"4h\"), percent (0-100), start (date), deadline (date or \"none\"), notes, people (\"Ana, Sam[50%]\"), after (comma-separated tasks it comes after), best and worst (best/worst case in days, used by the forecast), or a custom column's name. The plan is rescheduled; call save_plan to write it.",
            json!({"path": path_prop(), "task": task_prop(), "fields": {"type": "object", "additionalProperties": {"type": "string"}}}),
            &["path", "task", "fields"]
        ),
        tool(
            "add_task",
            "Add a task typed as a sentence, e.g. \"Bake cake 2 days after Buy flour @Sam\" (length, links and people are understood; a plain name is left alone). Optionally as a subtask of `under`. Call save_plan to write it.",
            json!({"path": path_prop(), "sentence": {"type": "string"}, "under": task_prop()}),
            &["path", "sentence"]
        ),
        tool("delete_task", "Delete a task (and its subtasks). Call save_plan to write it.", json!({"path": path_prop(), "task": task_prop()}), &["path", "task"]),
        tool(
            "save_plan",
            "Write the plan's changes. Without `to` the file is updated in place (a .mpp keeps everything PlanDeck doesn't show, and the original is kept as a backup the first time); with `to` a copy is saved in the format its extension says (.mpp, .xml, .mpx, .csv, .plandeck).",
            json!({"path": path_prop(), "to": {"type": "string"}}),
            &["path"]
        ),
        tool("compare_plans", "What changed between two versions of a plan: tasks added, removed and changed (field by field), people, and how far the finish moved.", json!({"older": path_prop(), "newer": path_prop()}), &["older", "newer"]),
        tool(
            "forecast",
            "Odds of finishing on time (Monte Carlo): chance of meeting the planned finish, the 50/80/95% finish dates, chances of meeting each deadline and the tasks that drive the risk. Tasks without their own best/worst case get the `spread`.",
            json!({"path": path_prop(), "runs": {"type": "integer", "minimum": 10, "maximum": 20000}, "spread": {"type": "string", "enum": ["exact", "some", "lots"]}}),
            &["path"]
        ),
        tool(
            "get_back_on_track",
            "Ways to make a late plan meet a date. PlanDeck follows the tasks that decide when the goal is done and tries overlapping tasks, dropping waits between them, freeing pinned dates and adding people who are free then; it returns ranked options (A, B, ...) with the date each gives, the chance of making it, extra cost and what to watch out for. Without `by`: the first missed deadline, or else the baseline finish. With `apply` (\"A\") that option's changes are made in the open plan; call save_plan to write them.",
            json!({"path": path_prop(), "by": {"type": "string", "description": "The date it's needed by"}, "task": task_prop(), "apply": {"type": "string", "description": "An option to make the changes of, e.g. \"A\""}}),
            &["path"]
        ),
        tool(
            "status_report",
            "A status report in plain words: health, progress, finish date, what was done and what slipped since an earlier version (`since`, or the version from about a week ago that PlanDeck kept), what needs attention and what's coming up. With `pdf` it's also written as a PDF there.",
            json!({"path": path_prop(), "since": {"type": "string", "description": "An older copy of the plan to compare with"}, "pdf": {"type": "string", "description": "Where to write a PDF of the report"}}),
            &["path"]
        ),
    ])
}

impl Server {
    /// `handle`, except that a request that hits a bug (a panic) is answered with an error
    /// instead of ending the server, and the open plans are put back as they were before it,
    /// so their unsaved changes aren't lost and nothing is left half-changed.
    pub fn handle_safely(&mut self, msg: &Value) -> Option<Value> {
        let before = self.plans.clone();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.handle(msg))) {
            Ok(reply) => reply,
            Err(e) => {
                self.plans = before;
                let why = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied()).unwrap_or("unknown error");
                let id = msg.get("id").cloned()?;
                Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": format!("PlanDeck hit a bug handling this request ({why}). Nothing was changed: open plans are as they were before it.")}}))
            }
        }
    }

    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        // notifications get no answer
        let id = id?;
        let result = match method {
            "initialize" => {
                let v = msg
                    .pointer("/params/protocolVersion")
                    .and_then(|v| v.as_str())
                    .filter(|v| PROTOCOLS.contains(v))
                    .unwrap_or(PROTOCOL);
                Ok(json!({
                    "protocolVersion": v,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "plandeck", "title": "PlanDeck", "version": crate::update::CURRENT},
                    "instructions": "Tools for Microsoft Project plans (.mpp and others). Open a plan with open_plan, find tasks with list_tasks, change them with update_task/add_task/delete_task, then save_plan. forecast gives the odds of finishing on time; get_back_on_track finds ways to meet a date; status_report writes a report; compare_plans shows what changed between two files.",
                }))
            }
            "ping" => Ok(json!({})),
            // a bug in the middle of changing a plan, for the tests
            #[cfg(test)]
            "test/panic" => {
                for o in self.plans.values_mut() {
                    o.plan.tasks.clear();
                }
                panic!("on purpose")
            }
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => {
                let name = msg
                    .pointer("/params/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let args = msg
                    .pointer("/params/arguments")
                    .cloned()
                    .unwrap_or(json!({}));
                Ok(match self.call(name, &args) {
                    Ok(v) => {
                        json!({"content": [{"type": "text", "text": text_of(&v)}], "structuredContent": v, "isError": false})
                    }
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                })
            }
            _ => Err(json!({"code": -32601, "message": format!("Unknown method {method}")})),
        };
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        })
    }

    fn plan(&mut self, args: &Value, key: &str) -> Result<(PathBuf, &mut Open), String> {
        let raw = args
            .get(key)
            .and_then(|v| v.as_str())
            .ok_or(format!("`{key}` is required"))?;
        let path = PathBuf::from(raw);
        let key = std::fs::canonicalize(&path).unwrap_or(path.clone());
        // a plan without changes here is read again when the file was saved elsewhere since
        let stale = self.plans.get(&key).is_some_and(|o| !o.changed && o.stamp != modified(&path));
        if stale || !self.plans.contains_key(&key) {
            let stamp = modified(&path);
            let print = crate::files::file_fingerprint(&path);
            let p = cli::open(&path)?;
            self.plans.insert(
                key.clone(),
                Open {
                    read: p.clone(),
                    plan: p,
                    changed: false,
                    stamp,
                    print,
                },
            );
        }
        let o = self.plans.get_mut(&key).ok_or("plan not open")?;
        Ok((key, o))
    }

    pub fn call(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
        match name {
            "open_plan" => {
                let (_, o) = self.plan(args, "path")?;
                let mut v = cli::info_json(&o.plan);
                v["unsaved_changes"] = json!(o.changed);
                Ok(v)
            }
            "list_tasks" => {
                let (_, o) = self.plan(args, "path")?;
                let search = s("search").map(|x| x.to_lowercase());
                let open_only = args
                    .get("open_only")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let p = &o.plan;
                let list: Vec<Value> = (0..p.tasks.len())
                    .filter(|&i| {
                        search
                            .as_ref()
                            .is_none_or(|q| p.tasks[i].name.to_lowercase().contains(q))
                    })
                    .filter(|&i| !open_only || p.tasks[i].percent < 100)
                    .map(|i| cli::task_json(p, i))
                    .collect();
                Ok(json!({"tasks": list}))
            }
            "get_task" => {
                let (_, o) = self.plan(args, "path")?;
                let i = cli::find_task(&o.plan, &s("task").unwrap_or_default())?;
                let mut v = cli::task_json(&o.plan, i);
                v["why_these_dates"] = json!(crate::easy::explain_dates(
                    &o.plan,
                    i,
                    chrono::Local::now().date_naive()
                ));
                Ok(v)
            }
            "update_task" => {
                let (_, o) = self.plan(args, "path")?;
                let i = cli::find_task(&o.plan, &s("task").unwrap_or_default())?;
                let fields: Vec<(String, String)> = args
                    .get("fields")
                    .and_then(|f| f.as_object())
                    .ok_or("`fields` is required")?
                    .iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            v.as_str()
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| v.to_string()),
                        )
                    })
                    .collect();
                let mut p = o.plan.clone();
                let said = cli::set_fields(&mut p, i, &fields)?;
                o.plan = p;
                o.changed = true;
                Ok(
                    json!({"task": cli::task_json(&o.plan, i), "done": said, "project_finish": o.plan.finish_date().format("%Y-%m-%d").to_string()}),
                )
            }
            "add_task" => {
                let (_, o) = self.plan(args, "path")?;
                let under = match s("under") {
                    Some(u) => Some(cli::find_task(&o.plan, &u)?),
                    None => None,
                };
                let mut p = o.plan.clone();
                let (i, said) = cli::add_task(&mut p, &s("sentence").unwrap_or_default(), under)?;
                o.plan = p;
                o.changed = true;
                Ok(json!({"task": cli::task_json(&o.plan, i), "understood": said}))
            }
            "delete_task" => {
                let (_, o) = self.plan(args, "path")?;
                let i = cli::find_task(&o.plan, &s("task").unwrap_or_default())?;
                let name = o.plan.tasks[i].name.clone();
                let n = o.plan.subtree_end(i) - i;
                o.plan.delete_rows(&[i]);
                o.plan.schedule();
                o.changed = true;
                Ok(json!({"deleted": name, "tasks_removed": n}))
            }
            "save_plan" => {
                let raw = s("path").ok_or("`path` is required")?;
                let (key, o) = self.plan(args, "path")?;
                let to = match s("to") {
                    Some(t) => {
                        let t = PathBuf::from(t);
                        writable_as(&t, PLAN_EXTS)?;
                        t
                    }
                    None => PathBuf::from(&raw),
                };
                let in_place = cli_same(&to, &key);
                // A .mpp is saved by putting the changes into the file on disk; once that file
                // was changed elsewhere, the changes made here would be mixed into the new one.
                let mpp = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mpp") || e.eq_ignore_ascii_case("mpt"));
                let changed_elsewhere = o.stamp != modified(&key) || o.print != crate::files::file_fingerprint(&key);
                if changed_elsewhere && (in_place || (mpp(&to) && mpp(&key))) {
                    return Err(format!(
                        "{} was changed elsewhere since it was opened here, and saving would overwrite or mix in those changes. To keep these changes, save a copy with `to` as a .xml or .plandeck file.",
                        key.file_name().unwrap_or_default().to_string_lossy()
                    ));
                }
                let msg = cli::save_checked(&o.plan, &to, Some((Path::new(&raw), &o.read)), o.print)?;
                if in_place {
                    o.read = o.plan.clone();
                    o.changed = false;
                    o.stamp = modified(&key);
                    o.print = crate::files::file_fingerprint(&key);
                }
                Ok(json!({"saved": to.to_string_lossy(), "message": msg}))
            }
            "compare_plans" => {
                let a = self.plan(args, "older")?.1.plan.clone();
                let b = self.plan(args, "newer")?.1.plan.clone();
                Ok(cli::comparison_json(&crate::diff::compare(&a, &b)))
            }
            "forecast" => {
                let runs = args
                    .get("runs")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(crate::forecast::RUNS as u64)
                    .clamp(10, 20000) as usize;
                let spread = cli::parse_spread(s("spread").as_deref());
                let (_, o) = self.plan(args, "path")?;
                let f = crate::forecast::run(&o.plan, runs, spread, |_| true);
                Ok(cli::forecast_json(&f))
            }
            "get_back_on_track" => {
                let (_, o) = self.plan(args, "path")?;
                let goal = cli::rescue_goal(&o.plan, s("task").as_deref(), s("by").as_deref())?;
                let mut r = crate::recovery::find(&o.plan, &goal);
                crate::recovery::add_odds(&o.plan, &mut r, crate::recovery::ODDS_RUNS, |_| {});
                let mut v = cli::rescue_json(&r, &o.plan);
                if let Some(a) = s("apply") {
                    let k = cli::option_index(&a, r.fixes.len())?;
                    let mut p = o.plan.clone();
                    crate::recovery::apply_all(&mut p, &r.fixes[k].moves());
                    p.schedule();
                    v["applied"] = json!(a.to_uppercase());
                    v["now_done"] = json!(goal.finish_in(&p).format("%Y-%m-%d").to_string());
                    o.plan = p;
                    o.changed = true;
                }
                Ok(v)
            }
            "status_report" => {
                let raw = s("path").ok_or("`path` is required")?;
                let since = s("since").map(PathBuf::from);
                let pdf = s("pdf");
                if let Some(pdf) = &pdf {
                    writable_as(Path::new(pdf), &["pdf"])?;
                }
                let (_, o) = self.plan(args, "path")?;
                let r = cli::build_report(Path::new(&raw), &o.plan, since.as_deref(), true)?;
                let mut v = json!({"report": r.text(), "health": r.health.label()});
                if let Some(pdf) = pdf {
                    std::fs::write(&pdf, r.pdf())
                        .map_err(|e| format!("Couldn't write {pdf}: {e}"))?;
                    v["pdf"] = json!(pdf);
                }
                Ok(v)
            }
            _ => Err(format!("Unknown tool {name}")),
        }
    }
}

/// File types a plan can be saved as.
const PLAN_EXTS: &[&str] = &["mpp", "mpt", "xml", "mpx", "csv", "ics", "plandeck"];

/// Checks a path a tool was asked to write: it has to end in one of `exts`, can't be hidden or
/// in a hidden folder (like ~/.ssh), and a file already there has to be one of that type, so a
/// tool can't be used to overwrite other files.
fn writable_as(path: &Path, exts: &[&str]) -> Result<(), String> {
    let shown = path.display();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !exts.contains(&ext.as_str()) {
        return Err(format!("{shown}: can only write .{} files", exts.join(", .")));
    }
    let hidden = |p: &Path| p.components().any(|c| matches!(c, std::path::Component::Normal(n) if n.to_string_lossy().starts_with('.')));
    // where it really goes, through any links (for a new file, through its folder's)
    let real = std::fs::canonicalize(path).ok().or_else(|| {
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Some(std::fs::canonicalize(dir).ok()?.join(path.file_name()?))
    });
    if hidden(path) || real.as_deref().is_some_and(hidden) {
        return Err(format!("{shown}: won't write hidden files or into hidden folders"));
    }
    if std::fs::symlink_metadata(path).is_ok() {
        let ok = match ext.as_str() {
            "pdf" => std::fs::read(path).is_ok_and(|b| b.starts_with(b"%PDF")),
            "ics" => std::fs::read(path).is_ok_and(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').trim_start().starts_with("BEGIN:VCALENDAR")),
            _ => crate::files::open_any(path).is_ok(),
        };
        if !ok {
            return Err(format!("{shown} already exists and isn't a .{ext} file, so it won't be overwritten"));
        }
    }
    Ok(())
}

fn cli_same(a: &Path, canon: &Path) -> bool {
    std::fs::canonicalize(a)
        .map(|x| x == canon)
        .unwrap_or(false)
}

/// The text shown to the model for a tool result: the report itself for reports, else JSON.
fn text_of(v: &Value) -> String {
    if let Some(r) = v.get("report").and_then(|r| r.as_str()) {
        return r.to_string();
    }
    serde_json::to_string_pretty(v).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(s: &mut Server, id: i64, method: &str, params: Value) -> Value {
        s.handle(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .unwrap()
    }

    #[test]
    fn a_bug_in_a_request_answers_with_an_error_and_keeps_the_plans() {
        let mut p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let mut s = Server::default();
        let mut edited = p.clone();
        edited.tasks[2].percent = 40;
        s.plans.insert(PathBuf::from("plan.xml"), Open { plan: edited, read: p, changed: true, stamp: None, print: None });
        let r = s.handle_safely(&json!({"jsonrpc": "2.0", "id": 7, "method": "test/panic"})).unwrap();
        assert_eq!(r["id"], 7);
        assert_eq!(r["error"]["code"], -32603, "{r}");
        assert!(r["error"]["message"].as_str().unwrap().contains("on purpose"));
        // the unsaved edit is still there, and the server still answers
        let o = &s.plans[&PathBuf::from("plan.xml")];
        assert!(o.changed && o.plan.tasks[2].percent == 40);
        assert_eq!(s.handle_safely(&json!({"jsonrpc": "2.0", "id": 8, "method": "ping"})).unwrap()["result"], json!({}));
    }

    #[test]
    fn handshake_lists_tools_and_edits_a_plan() {
        let _lock = crate::history::TEST_DATA_DIR
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("plandeck-mcp-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("PLANDECK_DATA_DIR", &dir);
        let file = dir.join("plan.xml");
        let mut p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        crate::files::save_xml(&p, &file).unwrap();
        let mut s = Server::default();
        let init = call(
            &mut s,
            1,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "plandeck");
        assert!(s
            .handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .is_none());
        let list = call(&mut s, 2, "tools/list", json!({}));
        assert!(list["result"]["tools"].as_array().unwrap().len() >= 9);
        let path = file.to_string_lossy().to_string();
        let r = call(
            &mut s,
            3,
            "tools/call",
            json!({"name": "update_task", "arguments": {"path": path, "task": "3", "fields": {"percent": "40", "notes": "via MCP"}}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert_eq!(
            r["result"]["structuredContent"]["task"]["percent_complete"],
            40
        );
        let r = call(
            &mut s,
            4,
            "tools/call",
            json!({"name": "save_plan", "arguments": {"path": path}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let back = crate::files::open_any(&file).unwrap();
        assert_eq!(back.tasks[2].notes, "via MCP");
        let r = call(
            &mut s,
            5,
            "tools/call",
            json!({"name": "forecast", "arguments": {"path": path, "runs": 50}}),
        );
        assert!(r["result"]["structuredContent"]["p80"].is_string(), "{r}");
        let r = call(
            &mut s,
            6,
            "tools/call",
            json!({"name": "get_task", "arguments": {"path": path, "task": "no such task anywhere"}}),
        );
        assert_eq!(r["result"]["isError"], true);
        let r = call(&mut s, 7, "nope", json!({}));
        assert_eq!(r["error"]["code"], -32601);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tools_only_write_plan_and_pdf_files() {
        let _lock = crate::history::TEST_DATA_DIR
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("plandeck-mcp-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("PLANDECK_DATA_DIR", &dir);
        let file = dir.join("plan.xml");
        let mut p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        crate::files::save_xml(&p, &file).unwrap();
        let other = dir.join("notes.xml");
        std::fs::write(&other, "keep me").unwrap();
        let path = file.to_string_lossy().to_string();
        let mut s = Server::default();
        let mut tool = |name: &str, args: Value| {
            let r = call(&mut s, 1, "tools/call", json!({"name": name, "arguments": args}));
            r["result"].clone()
        };
        for bad in ["shell.rc", ".zshrc", "x.sh"] {
            let r = tool("save_plan", json!({"path": path, "to": dir.join(bad)}));
            assert_eq!(r["isError"], true, "{bad}: {r}");
        }
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        let r = tool("save_plan", json!({"path": path, "to": dir.join(".hidden/plan.xml")}));
        assert_eq!(r["isError"], true, "{r}");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join(".hidden"), dir.join("shown")).unwrap();
            let r = tool("save_plan", json!({"path": path, "to": dir.join("shown/plan.xml")}));
            assert_eq!(r["isError"], true, "{r}");
        }
        let r = tool("save_plan", json!({"path": path, "to": other}));
        assert_eq!(r["isError"], true, "{r}");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "keep me");
        let r = tool("save_plan", json!({"path": path, "to": dir.join("copy.plandeck")}));
        assert_eq!(r["isError"], false, "{r}");
        // a plan file already there can be saved over
        let r = tool("save_plan", json!({"path": path, "to": dir.join("copy.plandeck")}));
        assert_eq!(r["isError"], false, "{r}");

        let r = tool("status_report", json!({"path": path, "pdf": dir.join("report.txt")}));
        assert_eq!(r["isError"], true, "{r}");
        let r = tool("status_report", json!({"path": path, "pdf": other.with_extension("pdf")}));
        assert_eq!(r["isError"], false, "{r}");
        std::fs::write(dir.join("not.pdf"), "text").unwrap();
        let r = tool("status_report", json!({"path": path, "pdf": dir.join("not.pdf")}));
        assert_eq!(r["isError"], true, "{r}");
        assert_eq!(std::fs::read_to_string(dir.join("not.pdf")).unwrap(), "text");

        // the plan changed on disk after a change here: no in-place save
        let r = tool("update_task", json!({"path": path, "task": "3", "fields": {"percent": "40"}}));
        assert_eq!(r["isError"], false, "{r}");
        std::thread::sleep(std::time::Duration::from_millis(20));
        crate::files::save_xml(&p, &file).unwrap();
        let r = tool("save_plan", json!({"path": path}));
        assert_eq!(r["isError"], true, "{r}");
        assert!(r["content"][0]["text"].as_str().unwrap().contains(".plandeck"), "{r}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_edit_elsewhere_that_keeps_the_time_still_blocks_the_save() {
        let _lock = crate::history::TEST_DATA_DIR
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("plandeck-mcp-print-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("PLANDECK_DATA_DIR", &dir);
        let file = dir.join("plan.xml");
        let mut p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        crate::files::save_xml(&p, &file).unwrap();
        let path = file.to_string_lossy().to_string();
        let mut s = Server::default();
        let r = call(&mut s, 1, "tools/call", json!({"name": "update_task", "arguments": {"path": path, "task": "3", "fields": {"percent": "40"}}}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        // saved elsewhere within the same moment: the modified time doesn't change
        let when = modified(&file).unwrap();
        p.name = "Changed elsewhere".into();
        crate::files::save_xml(&p, &file).unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(when).unwrap();
        let r = call(&mut s, 2, "tools/call", json!({"name": "save_plan", "arguments": {"path": path}}));
        assert_eq!(r["result"]["isError"], true, "{r}");
        assert!(crate::files::open_any(&file).unwrap().name == "Changed elsewhere");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn answers_with_a_protocol_version_it_supports() {
        let mut s = Server::default();
        let r = call(&mut s, 1, "initialize", json!({"protocolVersion": "2024-11-05"}));
        assert_eq!(r["result"]["protocolVersion"], "2024-11-05");
        let r = call(&mut s, 2, "initialize", json!({"protocolVersion": "1999-01-01"}));
        assert_eq!(r["result"]["protocolVersion"], PROTOCOL);
    }
}
