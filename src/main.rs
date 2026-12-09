#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// The command-line tools in `main` (dumping, test saves) are desktop-only, so the browser build
// leaves some helpers unused.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

mod ai;
mod app;
mod assistant;
mod calendar;
mod chart;
mod cli;
mod csv;
mod dialogs;
mod diff;
mod easy;
mod files;
mod forecast;
#[cfg(test)]
mod fuzz;
mod gantt;
mod history;
mod ical;
mod mcp;
mod model;
#[cfg(test)]
mod perf;
#[cfg(target_os = "macos")]
mod macos_open;
mod modern;
mod mpp;
mod mppbuild;
mod mppwrite;
mod mpx;
mod pdf;
mod recovery;
mod power;
mod report;
mod share;
mod grid;
mod icons;
mod shell;
mod storage;
// The proxies the system's network settings name, for update downloads.
#[cfg(not(target_arch = "wasm32"))]
mod sysproxy;
mod touch;
mod templates;
mod theme;
// The browser build has nothing to update: it always runs the version the page serves.
#[cfg_attr(target_arch = "wasm32", path = "update_web.rs")]
mod update;
mod views;
mod workload;
mod xmlio;

/// The command the first argument names (`mcp`, `--diff`, `-h`, …), unless it is written as a
/// path to a file (with a folder or an extension).
#[cfg(not(target_arch = "wasm32"))]
fn command_of(arg: &str) -> Option<&'static str> {
    if arg.contains(['/', '\\']) || std::path::Path::new(arg).extension().is_some() {
        return None;
    }
    if arg == "-h" {
        return Some("help");
    }
    let cmd = arg.trim_start_matches("--");
    cli::COMMANDS.iter().copied().find(|c| *c == cmd)
}

/// The argument after the option at `i`, or a message and exit when it's missing.
#[cfg(not(target_arch = "wasm32"))]
fn value_after(args: &[String], i: usize) -> &str {
    args.get(i + 1).map(String::as_str).unwrap_or_else(|| {
        eprintln!("ERROR: {} needs a value", args[i]);
        std::process::exit(2)
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    use std::path::PathBuf;
    let args: Vec<String> = std::env::args().collect();
    // Commands: `plandeck diff a.mpp b.mpp`, `plandeck mcp`, … (a file named like a command
    // opens when given as a path, like ./mcp)
    if let Some(cmd) = args.get(1).and_then(|a| command_of(a)) {
        // MCP talks over the pipes it was started with
        if cmd != "mcp" {
            attach_console();
        }
        let mut rest = args[1..].to_vec();
        rest[0] = cmd.to_string();
        std::process::exit(cli::run(&rest));
    }
    if args.len() >= 3 && args[1] == "--dump" {
        match files::open_any(std::path::Path::new(&args[2])) {
            Ok(p) => print!("{}", files::dump(&p)),
            Err(e) => {
                eprintln!("ERROR: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // Make the built-in empty project from Microsoft Project's samples: base, donor, output.
    if args.len() >= 5 && args[1] == "--make-seed" {
        let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| {
            eprintln!("ERROR: {p}: {e}");
            std::process::exit(1)
        });
        match mppbuild::make_seed(&read(&args[2]), &read(&args[3])) {
            Ok(b) => {
                std::fs::write(&args[4], b).expect("write");
                println!("seed written");
            }
            Err(e) => {
                eprintln!("ERROR: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // Build a new .mpp file from the built-in empty project (or from a file used as the
    // template with --from): the sample plan, or the plan in a file given with --plan.
    if args.len() >= 3 && args[1] == "--mpp-new-test" {
        let out = &args[2];
        let mut p = if let Some(i) = args.iter().position(|a| a == "--plan") {
            files::open_any(std::path::Path::new(value_after(&args, i))).unwrap_or_else(|e| {
                eprintln!("ERROR: {e}");
                std::process::exit(1)
            })
        } else {
            // the sample plan with more of what Project files hold
            let mut p = model::Project::sample(chrono::Local::now().date_naive());
            let d0 = p.tasks[0].start.date();
            p.calendars[0].exceptions.push(calendar::CalException { name: "Company day".into(), from: d0 + chrono::Duration::days(14), to: d0 + chrono::Duration::days(15), periods: vec![] });
            p.calendars[0].exceptions.push(calendar::CalException { name: "Short Friday".into(), from: d0 + chrono::Duration::days(25), to: d0 + chrono::Duration::days(25), periods: vec![(480, 720)] });
            let night = p.alloc_cal_uid();
            let mut nc = calendar::WorkCalendar::standard(night);
            nc.name = "Night shift".into();
            for d in 1..6 {
                nc.week[d] = Some(vec![(0, 180), (1260, 1440)]);
            }
            p.calendars.push(nc);
            p.tasks[11].calendar = Some(night);
            let at = p.tasks[8].start + chrono::Duration::days(1);
            p.set_constraint(8, model::ConstraintType::Snet, Some(at));
            let (u13, u16) = (p.tasks[13].uid, p.tasks[16].uid);
            p.tasks[12].preds.push(model::Link { pred: u13, kind: model::LinkType::FF, lag: 240 });
            p.tasks[18].preds.push(model::Link { pred: u16, kind: model::LinkType::SF, lag: -120 });
            let mat = p.alloc_res_uid();
            let mut m = model::Resource::new(mat, "Packing boxes");
            m.kind = model::ResKind::Material;
            m.rate = 2.5;
            m.cost_per_use = 10.0;
            p.resources.push(m);
            p.tasks[13].assignments.push(model::Assignment::new(mat, 40.0, 0));
            p.tasks[17].mode = model::TaskMode::Manual;
            p.tasks[17].manual_start = Some(p.tasks[17].start);
            p.tasks[17].priority = 800;
            p
        };
        p.schedule();
        let res = if let Some(i) = args.iter().position(|a| a == "--from") {
            let bytes = std::fs::read(value_after(&args, i)).expect("read template");
            let base = mpp::read_mpp_bytes(bytes.clone(), "template").unwrap_or_else(|e| {
                eprintln!("ERROR: {e}");
                std::process::exit(1)
            });
            mppbuild::build_mpp(mppbuild::Template::Original(&bytes, &base), &p)
        } else {
            mppbuild::build_mpp(mppbuild::Template::Seed, &p)
        };
        match res {
            Ok(b) => {
                std::fs::write(out, b).expect("write");
                println!("saved: {} tasks, {} resources", p.tasks.len(), p.resources.len());
            }
            Err(e) => {
                eprintln!("ERROR: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // Rebuild a .mpp file after changes to its structure: open, insert, delete and indent
    // tasks, add a resource, a link and an assignment, save into a copy.
    if args.len() >= 4 && args[1] == "--mpp-rebuild-test" {
        let bytes = std::fs::read(&args[2]).expect("read");
        let base = mpp::read_mpp_bytes(bytes.clone(), "test").unwrap_or_else(|e| {
            eprintln!("ERROR: {e}");
            std::process::exit(1)
        });
        let mut p = base.clone();
        let leaves: Vec<usize> = (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).collect();
        // a new task after the second leaf, on its level
        let at = leaves.get(1).copied().unwrap_or(0) + 1;
        let uid = p.alloc_uid();
        let mut t = model::Task::new(uid, "Yeni görev", 2 * p.minutes_per_day);
        t.level = p.tasks[at - 1].level;
        let prev = p.tasks[at - 1].uid;
        t.preds.push(model::Link { pred: prev, kind: model::LinkType::FS, lag: 0 });
        p.tasks.insert(at, t);
        // a new resource on the new task
        let ru = p.alloc_res_uid();
        p.resources.push(model::Resource::new(ru, "Yeni Kaynak"));
        p.tasks[at].assignments.push(model::Assignment::new(ru, 1.0, 2 * p.minutes_per_day));
        // delete a leaf further down, indent another under its predecessor
        let leaves: Vec<usize> = (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).collect();
        if let Some(&d) = leaves.get(5) {
            p.delete_rows(&[d]);
        }
        let leaves: Vec<usize> = (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).collect();
        if let Some(&k) = leaves.iter().find(|&&k| k > 0 && k + 1 < p.tasks.len() && !p.tasks[k - 1].summary && p.tasks[k - 1].level == p.tasks[k].level && p.tasks[k + 1].level <= p.tasks[k].level) {
            p.tasks[k].level += 1;
        }
        p.normalize_levels();
        p.schedule();
        match mppbuild::build_mpp(mppbuild::Template::Original(&bytes, &base), &p) {
            Ok(b) => {
                std::fs::write(&args[3], b).expect("write");
                println!("saved: {} tasks, {} resources", p.tasks.len(), p.resources.len());
            }
            Err(e) => {
                eprintln!("ERROR: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // Check for saving into .mpp: open, make a few edits, save into a copy.
    if args.len() >= 4 && args[1] == "--mpp-edit-test" {
        let src = std::path::Path::new(&args[2]);
        let base = files::open_any(src).unwrap_or_else(|e| {
            eprintln!("ERROR: {e}");
            std::process::exit(1)
        });
        let mut p = base.clone();
        let leaves: Vec<usize> = (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).collect();
        let leaf = leaves.first().copied().unwrap_or(0);
        p.tasks[leaf].name = format!("{} (düzenlendi)", p.tasks[leaf].name);
        p.set_percent(leaf, 50);
        p.tasks[leaf].notes = "Not: çalışma güncellendi\nikinci satır".into();
        if let Some(&i) = leaves.get(3) {
            let d = p.tasks[i].duration + p.minutes_per_day;
            p.set_duration(i, d);
        }
        if let Some(&i) = leaves.last() {
            let at = p.tasks[i].start;
            p.set_constraint(i, model::ConstraintType::Mso, Some(at));
            p.tasks[i].deadline = Some(p.tasks[i].finish + chrono::Duration::days(7));
            p.tasks[i].priority = 700;
            if !p.tasks[i].assignments.is_empty() {
                p.set_assignment_units(i, 0, 0.5);
            }
        }
        if !p.custom_fields.is_empty() {
            p.set_custom_value(leaf, 0, "42.5".into());
        }
        if let Some(r) = p.resources.first_mut() {
            r.name = format!("{} Yeni", r.name);
            r.rate += 1.0;
        }
        p.schedule();
        match mppwrite::write_mpp(src, std::path::Path::new(&args[3]), &base, &p) {
            Ok((t, r)) => println!("saved: {t} tasks, {r} people updated"),
            Err(e) => {
                eprintln!("ERROR: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if args.len() >= 2 && args[1] == "--self-update" {
        match update::self_update_cli() {
            Ok(m) => println!("{m}"),
            Err(e) => {
                eprintln!("ERROR: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if args.len() >= 4 && args[1] == "--export-xml" {
        let p = files::open_any(std::path::Path::new(&args[2])).unwrap_or_else(|e| {
            eprintln!("ERROR: {e}");
            std::process::exit(1)
        });
        files::save_xml(&p, std::path::Path::new(&args[3])).expect("export failed");
        return Ok(());
    }

    let mut shot: Option<PathBuf> = None;
    let mut open: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" && i + 1 < args.len() {
            shot = Some(PathBuf::from(&args[i + 1]));
            i += 2;
            continue;
        }
        if args[i] == "--view" && i + 1 < args.len() {
            std::env::set_var("PLANDECK_VIEW", &args[i + 1]);
            i += 2;
            continue;
        }
        if !args[i].starts_with("--") {
            open = Some(PathBuf::from(&args[i]));
        }
        i += 1;
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("PlanDeck")
        .with_inner_size([1440.0, 880.0])
        .with_min_inner_size([800.0, 500.0]);
    // macOS icons sit inside a transparent margin (824px art on a 1024px canvas) so the
    // Dock shows them at the same size as other apps; other platforms use the full-bleed art.
    #[cfg(target_os = "macos")]
    let icon_png: &[u8] = include_bytes!("../assets/icon/plandeck-macos.png");
    #[cfg(not(target_os = "macos"))]
    let icon_png: &[u8] = include_bytes!("../assets/icon/plandeck-icon.png");
    if let Ok(icon) = eframe::icon_data::from_png_bytes(icon_png) {
        viewport = viewport.with_icon(icon);
    }
    // macOS: no title bar strip; the content runs to the top edge and the traffic-light
    // buttons float over the sidebar. The app's own header areas drag the window.
    #[cfg(target_os = "macos")]
    {
        viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    }
    // PLANDECK_SHOT_FOREGROUND=1 lets the screenshot window take focus; on macOS a window
    // that never becomes active may not be redrawn, so the capture would never happen.
    let background_shot = shot.is_some() && std::env::var_os("PLANDECK_SHOT_FOREGROUND").is_none();
    if background_shot {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if background_shot {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = &mut options;
    options.run_and_return = false;
    #[cfg(target_os = "macos")]
    macos_open::install();

    eframe::run_native("PlanDeck", options, Box::new(move |cc| Ok(Box::new(app::PlanApp::new(cc, open, shot)))))
}

/// On Windows the app has no console of its own; print to the terminal it was started from.
#[cfg(target_os = "windows")]
fn attach_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    // ATTACH_PARENT_PROCESS; fails harmlessly when there's no console (e.g. stdio pipes for MCP)
    unsafe {
        AttachConsole(u32::MAX);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_console() {}

/// The browser build: runs in the page's `<canvas id="plandeck">` (see index.html).
#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;
    eframe::WebLogger::init(log::LevelFilter::Warn).ok();
    // The browser build can't carry on after a bug (it's built with panic = "abort"): say so on
    // the page instead of leaving it frozen. eframe's own hook (logging it) runs first.
    std::panic::set_hook(Box::new(|info| {
        let Some(note) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("loading")) else { return };
        let why = info.payload().downcast_ref::<String>().map(String::as_str).or_else(|| info.payload().downcast_ref::<&str>().copied()).unwrap_or("");
        let why: String = why.chars().map(|c| if matches!(c, '<' | '>' | '&' | '"') { ' ' } else { c }).take(300).collect();
        note.set_inner_html(&format!(
            "<p><b>PlanDeck stopped because of a bug.</b></p><p>Reload the page to go on. An unsaved plan is offered again from the copy kept every few seconds.</p><p><code>{why}</code></p>"
        ));
        let _ = note.remove_attribute("hidden");
    }));
    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window().and_then(|w| w.document()).expect("no page");
        let canvas = document.get_element_by_id("plandeck").expect("no canvas").unchecked_into::<web_sys::HtmlCanvasElement>();
        touch::ignore_finger_pointer_events();
        let started = eframe::WebRunner::new()
            .start(canvas, eframe::WebOptions::default(), Box::new(|cc| Ok(Box::new(app::PlanApp::new(cc, None, None)))))
            .await;
        if let Some(loading) = document.get_element_by_id("loading") {
            match started {
                // kept, hidden, to say so if a bug stops the page
                Ok(()) => drop(loading.set_attribute("hidden", "")),
                Err(e) => loading.set_inner_html(&format!("<p>PlanDeck couldn't start in this browser.</p><p><code>{e:?}</code></p>")),
            }
        }
    });
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn commands_win_over_files_unless_given_as_a_path() {
        assert_eq!(command_of("mcp"), Some("mcp"));
        assert_eq!(command_of("--diff"), Some("diff"));
        assert_eq!(command_of("-h"), Some("help"));
        assert_eq!(command_of("./mcp"), None);
        assert_eq!(command_of("mcp.mpp"), None);
        assert_eq!(command_of("plan.mpp"), None);
        assert_eq!(command_of("nope"), None);
    }
}
