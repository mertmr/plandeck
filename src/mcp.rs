//! `plandeck mcp`: Model Context Protocol server over stdio (JSON-RPC 2.0).

use crate::cli;
use crate::model::Project;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const PROTOCOL: &str = "2025-06-18";
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const PLAN_EXTS: &[&str] = &["mpp", "mpt", "xml", "mpx", "csv", "ics", "plandeck"];

#[derive(Clone)]
struct Open { plan: Project, read: Project, changed: bool, stamp: Option<std::time::SystemTime>, print: Option<u64> }

fn modified(path: &Path) -> Option<std::time::SystemTime> { std::fs::metadata(path).and_then(|m| m.modified()).ok() }

#[derive(Default)]
pub struct Server { plans: HashMap<PathBuf, Open> }

pub fn serve() -> Result<(), String> {
    let (stdin, mut out, mut server) = (std::io::stdin(), std::io::stdout(), Server::default());
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() { continue; }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => server.handle_safely(&msg),
            Err(e) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("Parse error: {e}")}})),
        };
        if let Some(r) = reply {
            writeln!(out, "{}", serde_json::to_string(&r).unwrap_or_default()).map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": props, "required": required}})
}

pub fn tools() -> Value {
    let pp = || json!({"type": "string", "description": "Path of the plan file (.mpp, .mpt, .xml, .mpx or .plandeck)"});
    let tp = || json!({"type": "string", "description": "The task: its ID (row number, e.g. \"12\"), \"uid:34\", or its name"});
    json!([
        tool("open_plan", "Open a Microsoft Project (.mpp) or other plan file and describe it: dates, progress, health, people and what needs attention.", json!({"path": pp()}), &["path"]),
        tool("list_tasks", "List the plan's tasks with ID, UID, outline, dates, duration, % complete, people, links, critical path and slack. Optionally only tasks whose name contains `search`, or only unfinished ones.", json!({"path": pp(), "search": {"type": "string"}, "open_only": {"type": "boolean"}}), &["path"]),
        tool("get_task", "Everything about one task, including a plain-words explanation of what decides its dates.", json!({"path": pp(), "task": tp()}), &["path", "task"]),
        tool("update_task", "Change a task. Fields (all optional, as text): name, duration (\"3d\", \"2w\", \"4h\"), percent (0-100), start (date), deadline (date or \"none\"), notes, people (\"Ana, Sam[50%]\"), after (comma-separated tasks it comes after), best and worst (best/worst case in days, used by the forecast), or a custom column's name. The plan is rescheduled; call save_plan to write it.", json!({"path": pp(), "task": tp(), "fields": {"type": "object", "additionalProperties": {"type": "string"}}}), &["path", "task", "fields"]),
        tool("add_task", "Add a task typed as a sentence, e.g. \"Bake cake 2 days after Buy flour @Sam\" (length, links and people are understood; a plain name is left alone). Optionally as a subtask of `under`. Call save_plan to write it.", json!({"path": pp(), "sentence": {"type": "string"}, "under": tp()}), &["path", "sentence"]),
        tool("delete_task", "Delete a task (and its subtasks). Call save_plan to write it.", json!({"path": pp(), "task": tp()}), &["path", "task"]),
        tool("save_plan", "Write the plan's changes. Without `to` the file is updated in place (a .mpp keeps everything PlanDeck doesn't show, and the original is kept as a backup the first time); with `to` a copy is saved in the format its extension says (.mpp, .xml, .mpx, .csv, .plandeck).", json!({"path": pp(), "to": {"type": "string"}}), &["path"]),
        tool("compare_plans", "What changed between two versions of a plan: tasks added, removed and changed (field by field), people, and how far the finish moved.", json!({"older": pp(), "newer": pp()}), &["older", "newer"]),
        tool("forecast", "Odds of finishing on time (Monte Carlo): chance of meeting the planned finish, the 50/80/95% finish dates, chances of meeting each deadline and the tasks that drive the risk. Tasks without their own best/worst case get the `spread`.", json!({"path": pp(), "runs": {"type": "integer", "minimum": 10, "maximum": 20000}, "spread": {"type": "string", "enum": ["exact", "some", "lots"]}}), &["path"]),
        tool("get_back_on_track", "Ways to make a late plan meet a date. PlanDeck follows the tasks that decide when the goal is done and tries overlapping tasks, dropping waits between them, freeing pinned dates and adding people who are free then; it returns ranked options (A, B, ...) with the date each gives, the chance of making it, extra cost and what to watch out for. Without `by`: the first missed deadline, or else the baseline finish. With `apply` (\"A\") that option's changes are made in the open plan; call save_plan to write them.", json!({"path": pp(), "by": {"type": "string", "description": "The date it's needed by"}, "task": tp(), "apply": {"type": "string", "description": "An option to make the changes of, e.g. \"A\""}}), &["path"]),
        tool("status_report", "A status report in plain words: health, progress, finish date, what was done and what slipped since an earlier version (`since`, or the version from about a week ago that PlanDeck kept), what needs attention and what's coming up. With `pdf` it's also written as a PDF there.", json!({"path": pp(), "since": {"type": "string", "description": "An older copy of the plan to compare with"}, "pdf": {"type": "string", "description": "Where to write a PDF of the report"}}), &["path"]),
    ])
}

impl Server {
    pub fn handle_safely(&mut self, msg: &Value) -> Option<Value> {
        let before = self.plans.clone();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.handle(msg))) {
            Ok(reply) => reply,
            Err(e) => {
                self.plans = before;
                let why = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied()).unwrap_or("unknown error");
                Some(json!({"jsonrpc": "2.0", "id": msg.get("id")?.clone(), "error": {"code": -32603, "message": format!("PlanDeck hit a bug handling this request ({why}). Nothing was changed: open plans are as they were before it.")}}))
            }
        }
    }

    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id")?.clone();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let result = match method {
            "initialize" => {
                let v = msg.pointer("/params/protocolVersion").and_then(Value::as_str).filter(|v| PROTOCOLS.contains(v)).unwrap_or(PROTOCOL);
                Ok(json!({
                    "protocolVersion": v, "capabilities": {"tools": {}},
                    "serverInfo": {"name": "plandeck", "title": "PlanDeck", "version": crate::update::CURRENT},
                    "instructions": "Tools for Microsoft Project plans (.mpp and others). Open a plan with open_plan, find tasks with list_tasks, change them with update_task/add_task/delete_task, then save_plan. forecast gives the odds of finishing on time; get_back_on_track finds ways to meet a date; status_report writes a report; compare_plans shows what changed between two files.",
                }))
            }
            "ping" => Ok(json!({})),
            #[cfg(test)]
            "test/panic" => { for o in self.plans.values_mut() { o.plan.tasks.clear(); } panic!("on purpose") }
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => {
                let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
                let args = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
                Ok(match self.call(name, &args) {
                    Ok(v) => {
                        let text = v.get("report").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| serde_json::to_string_pretty(&v).unwrap_or_default());
                        json!({"content": [{"type": "text", "text": text}], "structuredContent": v, "isError": false})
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
        let path = PathBuf::from(args.get(key).and_then(Value::as_str).ok_or(format!("`{key}` is required"))?);
        let canon = std::fs::canonicalize(&path).unwrap_or(path.clone());
        if self.plans.get(&canon).is_none_or(|o| !o.changed && o.stamp != modified(&path)) {
            let (stamp, print, p) = (modified(&path), crate::files::file_fingerprint(&path), cli::open(&path)?);
            self.plans.insert(canon.clone(), Open { read: p.clone(), plan: p, changed: false, stamp, print });
        }
        Ok((canon.clone(), self.plans.get_mut(&canon).ok_or("plan not open")?))
    }

    pub fn call(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_string);
        match name {
            "open_plan" => {
                let (_, o) = self.plan(args, "path")?;
                let mut v = cli::info_json(&o.plan);
                v["unsaved_changes"] = json!(o.changed);
                Ok(v)
            }
            "list_tasks" => {
                let (_, o) = self.plan(args, "path")?;
                let (search, open_only, p) = (s("search").map(|x| x.to_lowercase()), args.get("open_only").and_then(Value::as_bool).unwrap_or(false), &o.plan);
                let wbs = p.wbs_numbers();
                let list: Vec<Value> = (0..p.tasks.len())
                    .filter(|&i| search.as_ref().is_none_or(|q| p.tasks[i].name.to_lowercase().contains(q)) && (!open_only || p.tasks[i].percent < 100))
                    .map(|i| cli::task_json_with(p, i, &wbs)).collect();
                Ok(json!({"tasks": list}))
            }
            "get_task" => {
                let (_, o) = self.plan(args, "path")?;
                let i = cli::find_task(&o.plan, &s("task").unwrap_or_default())?;
                let mut v = cli::task_json(&o.plan, i);
                v["why_these_dates"] = json!(crate::easy::explain_dates(&o.plan, i, chrono::Local::now().date_naive()));
                Ok(v)
            }
            "update_task" => {
                let (_, o) = self.plan(args, "path")?;
                let i = cli::find_task(&o.plan, &s("task").unwrap_or_default())?;
                let fields: Vec<_> = args.get("fields").and_then(Value::as_object).ok_or("`fields` is required")?.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))).collect();
                let mut p = o.plan.clone();
                let said = cli::set_fields(&mut p, i, &fields)?;
                (o.plan, o.changed) = (p, true);
                Ok(json!({"task": cli::task_json(&o.plan, i), "done": said, "project_finish": o.plan.finish_date().format("%Y-%m-%d").to_string()}))
            }
            "add_task" => {
                let (_, o) = self.plan(args, "path")?;
                let under = s("under").map(|u| cli::find_task(&o.plan, &u)).transpose()?;
                let mut p = o.plan.clone();
                let (i, said) = cli::add_task(&mut p, &s("sentence").unwrap_or_default(), under)?;
                (o.plan, o.changed) = (p, true);
                Ok(json!({"task": cli::task_json(&o.plan, i), "understood": said}))
            }
            "delete_task" => {
                let (_, o) = self.plan(args, "path")?;
                let i = cli::find_task(&o.plan, &s("task").unwrap_or_default())?;
                let (name, n) = (o.plan.tasks[i].name.clone(), o.plan.subtree_end(i) - i);
                o.plan.delete_rows(&[i]); o.plan.schedule(); o.changed = true;
                Ok(json!({"deleted": name, "tasks_removed": n}))
            }
            "save_plan" => {
                let raw = s("path").ok_or("`path` is required")?;
                let (key, o) = self.plan(args, "path")?;
                let to = match s("to") { Some(t) => { let t = PathBuf::from(t); writable_as(&t, PLAN_EXTS)?; t } None => PathBuf::from(&raw) };
                let in_place = std::fs::canonicalize(&to).is_ok_and(|x| x == key);
                let changed_elsewhere = o.stamp != modified(&key) || o.print != crate::files::file_fingerprint(&key);
                if changed_elsewhere && (in_place || (cli::is_mpp(&to) && cli::is_mpp(&key))) {
                    return Err(format!("{} was changed elsewhere since it was opened here, and saving would overwrite or mix in those changes. To keep these changes, save a copy with `to` as a .xml or .plandeck file.", key.file_name().unwrap_or_default().to_string_lossy()));
                }
                let msg = cli::save_checked(&o.plan, &to, Some((Path::new(&raw), &o.read)), o.print)?;
                if in_place { (o.read, o.changed, o.stamp, o.print) = (o.plan.clone(), false, modified(&key), crate::files::file_fingerprint(&key)); }
                Ok(json!({"saved": to.to_string_lossy(), "message": msg}))
            }
            "compare_plans" => {
                let (a, b) = (self.plan(args, "older")?.1.plan.clone(), self.plan(args, "newer")?.1.plan.clone());
                Ok(cli::comparison_json(&crate::diff::compare(&a, &b)))
            }
            "forecast" => {
                let runs = args.get("runs").and_then(Value::as_u64).unwrap_or(crate::forecast::RUNS as u64).clamp(10, 20000) as usize;
                let (_, o) = self.plan(args, "path")?;
                Ok(cli::forecast_json(&crate::forecast::run(&o.plan, runs, cli::parse_spread(s("spread").as_deref()), |_| true)))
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
                    (o.plan, o.changed) = (p, true);
                }
                Ok(v)
            }
            "status_report" => {
                let (raw, since, pdf) = (s("path").ok_or("`path` is required")?, s("since").map(PathBuf::from), s("pdf"));
                if let Some(pdf) = &pdf { writable_as(Path::new(pdf), &["pdf"])?; }
                let (_, o) = self.plan(args, "path")?;
                let r = cli::build_report(Path::new(&raw), &o.plan, since.as_deref(), true)?;
                let mut v = json!({"report": r.text(), "health": r.health.label()});
                if let Some(pdf) = pdf {
                    std::fs::write(&pdf, r.pdf()).map_err(|e| format!("Couldn't write {pdf}: {e}"))?;
                    v["pdf"] = json!(pdf);
                }
                Ok(v)
            }
            _ => Err(format!("Unknown tool {name}")),
        }
    }
}

fn writable_as(path: &Path, exts: &[&str]) -> Result<(), String> {
    let (shown, ext) = (path.display(), path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default());
    if !exts.contains(&ext.as_str()) { return Err(format!("{shown}: can only write .{} files", exts.join(", ."))); }
    let hidden = |p: &Path| p.components().any(|c| matches!(c, std::path::Component::Normal(n) if n.to_string_lossy().starts_with('.')));
    let real = std::fs::canonicalize(path).ok().or_else(|| {
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Some(std::fs::canonicalize(dir).ok()?.join(path.file_name()?))
    });
    if hidden(path) || real.as_deref().is_some_and(hidden) { return Err(format!("{shown}: won't write hidden files or into hidden folders")); }
    if std::fs::symlink_metadata(path).is_ok() {
        let ok = match ext.as_str() {
            "pdf" => std::fs::read(path).is_ok_and(|b| b.starts_with(b"%PDF")),
            "ics" => std::fs::read(path).is_ok_and(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').trim_start().starts_with("BEGIN:VCALENDAR")),
            _ => crate::files::open_any(path).is_ok(),
        };
        if !ok { return Err(format!("{shown} already exists and isn't a .{ext} file, so it won't be overwritten")); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rpc(s: &mut Server, id: i64, method: &str, params: Value) -> Value {
        s.handle(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).unwrap()
    }

    struct Fixture { _lock: std::sync::MutexGuard<'static, ()>, dir: PathBuf, file: PathBuf, path: String, p: Project, s: Server }
    impl Fixture {
        fn new(tag: &str) -> Self {
            let lock = crate::history::TEST_DATA_DIR.lock().unwrap_or_else(|e| e.into_inner());
            let dir = std::env::temp_dir().join(format!("plandeck-mcp-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::env::set_var("PLANDECK_DATA_DIR", &dir);
            let file = dir.join("plan.xml");
            let mut p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
            p.schedule();
            crate::files::save_xml(&p, &file).unwrap();
            let path = file.to_string_lossy().to_string();
            Self { _lock: lock, dir, file, path, p, s: Server::default() }
        }
        fn tool(&mut self, name: &str, args: Value) -> Value { rpc(&mut self.s, 1, "tools/call", json!({"name": name, "arguments": args}))["result"].clone() }
    }
    impl Drop for Fixture { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

    #[test]
    fn a_bug_in_a_request_answers_with_an_error_and_keeps_the_plans() {
        let mut p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let (mut s, mut edited) = (Server::default(), p.clone());
        edited.tasks[2].percent = 40;
        s.plans.insert(PathBuf::from("plan.xml"), Open { plan: edited, read: p, changed: true, stamp: None, print: None });
        let r = s.handle_safely(&json!({"jsonrpc": "2.0", "id": 7, "method": "test/panic"})).unwrap();
        assert_eq!((&r["id"], &r["error"]["code"]), (&json!(7), &json!(-32603)));
        assert!(r["error"]["message"].as_str().unwrap().contains("on purpose"));
        let o = &s.plans[&PathBuf::from("plan.xml")];
        assert!(o.changed && o.plan.tasks[2].percent == 40);
        assert_eq!(s.handle_safely(&json!({"jsonrpc": "2.0", "id": 8, "method": "ping"})).unwrap()["result"], json!({}));
    }

    #[test]
    fn handshake_lists_tools_and_edits_a_plan() {
        let mut f = Fixture::new("test");
        let init = rpc(&mut f.s, 1, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}));
        assert_eq!(init["result"]["serverInfo"]["name"], "plandeck");
        assert!(f.s.handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        assert!(rpc(&mut f.s, 2, "tools/list", json!({}))["result"]["tools"].as_array().unwrap().len() >= 9);
        let p = f.path.clone();
        let r = f.tool("update_task", json!({"path": p, "task": "3", "fields": {"percent": "40", "notes": "via MCP"}}));
        assert_eq!((&r["isError"], &r["structuredContent"]["task"]["percent_complete"]), (&json!(false), &json!(40)));
        assert_eq!(f.tool("save_plan", json!({"path": p}))["isError"], false);
        assert_eq!(crate::files::open_any(&f.file).unwrap().tasks[2].notes, "via MCP");
        assert!(f.tool("forecast", json!({"path": p, "runs": 50}))["structuredContent"]["p80"].is_string());
        assert_eq!(f.tool("get_task", json!({"path": p, "task": "no such task anywhere"}))["isError"], true);
        assert_eq!(rpc(&mut f.s, 7, "nope", json!({}))["error"]["code"], -32601);
    }

    #[test]
    fn tools_only_write_plan_and_pdf_files() {
        let mut f = Fixture::new("paths");
        let (other, p) = (f.dir.join("notes.xml"), f.path.clone());
        std::fs::write(&other, "keep me").unwrap();
        for bad in ["shell.rc", ".zshrc", "x.sh"] {
            assert_eq!(f.tool("save_plan", json!({"path": p, "to": f.dir.join(bad)}))["isError"], true, "{bad}");
        }
        std::fs::create_dir_all(f.dir.join(".hidden")).unwrap();
        assert_eq!(f.tool("save_plan", json!({"path": p, "to": f.dir.join(".hidden/plan.xml")}))["isError"], true);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(f.dir.join(".hidden"), f.dir.join("shown")).unwrap();
            assert_eq!(f.tool("save_plan", json!({"path": p, "to": f.dir.join("shown/plan.xml")}))["isError"], true);
        }
        assert_eq!(f.tool("save_plan", json!({"path": p, "to": other}))["isError"], true);
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "keep me");
        for _ in 0..2 { assert_eq!(f.tool("save_plan", json!({"path": p, "to": f.dir.join("copy.plandeck")}))["isError"], false); }
        assert_eq!(f.tool("status_report", json!({"path": p, "pdf": f.dir.join("report.txt")}))["isError"], true);
        assert_eq!(f.tool("status_report", json!({"path": p, "pdf": other.with_extension("pdf")}))["isError"], false);
        std::fs::write(f.dir.join("not.pdf"), "text").unwrap();
        assert_eq!(f.tool("status_report", json!({"path": p, "pdf": f.dir.join("not.pdf")}))["isError"], true);
        assert_eq!(std::fs::read_to_string(f.dir.join("not.pdf")).unwrap(), "text");
        assert_eq!(f.tool("update_task", json!({"path": p, "task": "3", "fields": {"percent": "40"}}))["isError"], false);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let proj = f.p.clone();
        crate::files::save_xml(&proj, &f.file).unwrap();
        let r = f.tool("save_plan", json!({"path": p}));
        assert!(r["isError"] == true && r["content"][0]["text"].as_str().unwrap().contains(".plandeck"));
    }

    #[test]
    fn an_edit_elsewhere_that_keeps_the_time_still_blocks_the_save() {
        let mut f = Fixture::new("print");
        let p = f.path.clone();
        assert_eq!(f.tool("update_task", json!({"path": p, "task": "3", "fields": {"percent": "40"}}))["isError"], false);
        let when = modified(&f.file).unwrap();
        f.p.name = "Changed elsewhere".into();
        crate::files::save_xml(&f.p, &f.file).unwrap();
        std::fs::File::options().write(true).open(&f.file).unwrap().set_modified(when).unwrap();
        assert_eq!(f.tool("save_plan", json!({"path": p}))["isError"], true);
        assert_eq!(crate::files::open_any(&f.file).unwrap().name, "Changed elsewhere");
    }

    #[test]
    fn answers_with_a_protocol_version_it_supports() {
        let mut s = Server::default();
        assert_eq!(rpc(&mut s, 1, "initialize", json!({"protocolVersion": "2024-11-05"}))["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(rpc(&mut s, 2, "initialize", json!({"protocolVersion": "1999-01-01"}))["result"]["protocolVersion"], PROTOCOL);
    }
}
