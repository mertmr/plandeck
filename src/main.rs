#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

mod ai; mod app; mod assistant; mod calendar; mod chart; mod cli; mod csv; mod dialogs;
mod diff; mod easy; mod files; mod forecast; mod gantt; mod grid; mod history; mod ical;
mod icons; mod mcp; mod model; mod modern; mod mpp; mod mppbuild; mod mppwrite; mod mpx;
mod pdf; mod power; mod recovery; mod report; mod share; mod shell; mod storage; mod templates;
mod theme; mod touch; mod update; mod views; mod workload; mod xmlio;
#[cfg(test)] mod fuzz;
#[cfg(test)] mod perf;
#[cfg(target_os = "macos")] mod macos_open;
#[cfg(not(target_arch = "wasm32"))] mod sysproxy;

#[cfg(not(target_arch = "wasm32"))]
fn command_of(arg: &str) -> Option<&'static str> {
    if arg.contains(['/', '\\']) || std::path::Path::new(arg).extension().is_some() { return None; }
    if arg == "-h" { return Some("help"); }
    let cmd = arg.trim_start_matches("--");
    cli::COMMANDS.iter().copied().find(|&c| c == cmd)
}

#[cfg(not(target_arch = "wasm32"))]
fn run_flag(args: &[String]) -> Option<Result<(), String>> {
    use std::path::Path;
    let flag = args.get(1)?.as_str();
    let val = |k: &str| args.iter().position(|a| a == k).map(|i| args.get(i + 1).map(String::as_str).ok_or_else(|| format!("{k} needs a value")));
    let read_b = |p: &str| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    let leaves = |p: &model::Project| -> Vec<usize> { (0..p.tasks.len()).filter(|&i| !p.tasks[i].summary).collect() };
    Some(match flag {
        "--dump" if args.len() >= 3 => files::open_any(Path::new(&args[2])).map(|p| print!("{}", files::dump(&p))),
        "--export-xml" if args.len() >= 4 => files::open_any(Path::new(&args[2])).and_then(|p| files::save_xml(&p, Path::new(&args[3]))),
        "--self-update" => update::self_update_cli().map(|m| println!("{m}")),
        "--make-seed" if args.len() >= 5 => (|| {
            let b = mppbuild::make_seed(&read_b(&args[2])?, &read_b(&args[3])?)?;
            std::fs::write(&args[4], b).map_err(|e| e.to_string())?;
            println!("seed written");
            Ok(())
        })(),
        "--mpp-new-test" if args.len() >= 3 => (|| {
            let mut p = match val("--plan").transpose()? {
                Some(path) => files::open_any(Path::new(path))?,
                None => {
                    let mut p = model::Project::sample(chrono::Local::now().date_naive());
                    let d0 = p.tasks[0].start.date();
                    p.calendars[0].exceptions.extend([
                        calendar::CalException { name: "Company day".into(), from: d0 + chrono::Duration::days(14), to: d0 + chrono::Duration::days(15), periods: vec![] },
                        calendar::CalException { name: "Short Friday".into(), from: d0 + chrono::Duration::days(25), to: d0 + chrono::Duration::days(25), periods: vec![(480, 720)] },
                    ]);
                    let night = p.alloc_cal_uid();
                    let mut nc = calendar::WorkCalendar { name: "Night shift".into(), ..calendar::WorkCalendar::standard(night) };
                    for d in 1..6 { nc.week[d] = Some(vec![(0, 180), (1260, 1440)]); }
                    p.calendars.push(nc);
                    p.tasks[11].calendar = Some(night);
                    let at = p.tasks[8].start + chrono::Duration::days(1);
                    p.set_constraint(8, model::ConstraintType::Snet, Some(at));
                    let (u13, u16) = (p.tasks[13].uid, p.tasks[16].uid);
                    p.tasks[12].preds.push(model::Link { pred: u13, kind: model::LinkType::FF, lag: 240 });
                    p.tasks[18].preds.push(model::Link { pred: u16, kind: model::LinkType::SF, lag: -120 });
                    let mat = p.alloc_res_uid();
                    p.resources.push(model::Resource { kind: model::ResKind::Material, rate: 2.5, cost_per_use: 10.0, ..model::Resource::new(mat, "Packing boxes") });
                    p.tasks[13].assignments.push(model::Assignment::new(mat, 40.0, 0));
                    (p.tasks[17].mode, p.tasks[17].manual_start, p.tasks[17].priority) = (model::TaskMode::Manual, Some(p.tasks[17].start), 800);
                    p
                }
            };
            p.schedule();
            let b = match val("--from").transpose()? {
                Some(from) => { let raw = read_b(from)?; let base = mpp::read_mpp_bytes(raw.clone(), "template")?; mppbuild::build_mpp(mppbuild::Template::Original(&raw, &base), &p) }
                None => mppbuild::build_mpp(mppbuild::Template::Seed, &p),
            }.map_err(String::from)?;
            std::fs::write(&args[2], b).map_err(|e| e.to_string())?;
            println!("saved: {} tasks, {} resources", p.tasks.len(), p.resources.len());
            Ok(())
        })(),
        "--mpp-rebuild-test" if args.len() >= 4 => (|| {
            let bytes = read_b(&args[2])?;
            let base = mpp::read_mpp_bytes(bytes.clone(), "test")?;
            let mut p = base.clone();
            let at = leaves(&p).get(1).copied().unwrap_or(0) + 1;
            let (uid, prev, level, dur) = (p.alloc_uid(), p.tasks[at - 1].uid, p.tasks[at - 1].level, 2 * p.minutes_per_day);
            let ru = p.alloc_res_uid();
            p.resources.push(model::Resource::new(ru, "Yeni Kaynak"));
            p.tasks.insert(at, model::Task { level, preds: vec![model::Link { pred: prev, kind: model::LinkType::FS, lag: 0 }], assignments: vec![model::Assignment::new(ru, 1.0, dur)], ..model::Task::new(uid, "Yeni görev", dur) });
            if let Some(&d) = leaves(&p).get(5) { p.delete_rows(&[d]); }
            if let Some(&k) = leaves(&p).iter().find(|&&k| k > 0 && k + 1 < p.tasks.len() && !p.tasks[k - 1].summary && p.tasks[k - 1].level == p.tasks[k].level && p.tasks[k + 1].level <= p.tasks[k].level) { p.tasks[k].level += 1; }
            p.normalize_levels(); p.schedule();
            let b = mppbuild::build_mpp(mppbuild::Template::Original(&bytes, &base), &p).map_err(String::from)?;
            std::fs::write(&args[3], b).map_err(|e| e.to_string())?;
            println!("saved: {} tasks, {} resources", p.tasks.len(), p.resources.len());
            Ok(())
        })(),
        "--mpp-edit-test" if args.len() >= 4 => (|| {
            let src = Path::new(&args[2]);
            let base = files::open_any(src)?;
            let mut p = base.clone();
            let ls = leaves(&p);
            let leaf = ls.first().copied().unwrap_or(0);
            p.tasks[leaf].name.push_str(" (düzenlendi)");
            p.set_percent(leaf, 50);
            p.tasks[leaf].notes = "Not: çalışma güncellendi\nikinci satır".into();
            if let Some(&i) = ls.get(3) { let d = p.tasks[i].duration + p.minutes_per_day; p.set_duration(i, d); }
            if let Some(&i) = ls.last() {
                let at = p.tasks[i].start;
                p.set_constraint(i, model::ConstraintType::Mso, Some(at));
                (p.tasks[i].deadline, p.tasks[i].priority) = (Some(p.tasks[i].finish + chrono::Duration::days(7)), 700);
                if !p.tasks[i].assignments.is_empty() { p.set_assignment_units(i, 0, 0.5); }
            }
            if !p.custom_fields.is_empty() { p.set_custom_value(leaf, 0, "42.5".into()); }
            if let Some(r) = p.resources.first_mut() { r.name.push_str(" Yeni"); r.rate += 1.0; }
            p.schedule();
            let (t, r) = mppwrite::write_mpp(src, Path::new(&args[3]), &base, &p)?;
            println!("saved: {t} tasks, {r} people updated");
            Ok(())
        })(),
        _ => return None,
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    use std::path::PathBuf;
    let args: Vec<String> = std::env::args().collect();
    if let Some(cmd) = args.get(1).and_then(|a| command_of(a)) {
        if cmd != "mcp" { attach_console(); }
        let mut rest = args[1..].to_vec();
        rest[0] = cmd.to_string();
        std::process::exit(cli::run(&rest));
    }
    if let Some(res) = run_flag(&args) {
        if let Err(e) = res { eprintln!("ERROR: {e}"); std::process::exit(1); }
        return Ok(());
    }
    let (mut shot, mut open, mut it) = (None, None, args.iter().skip(1));
    while let Some(a) = it.next() {
        match a.as_str() {
            "--screenshot" => if let Some(v) = it.next() { shot = Some(PathBuf::from(v)); },
            "--view" => if let Some(v) = it.next() { std::env::set_var("PLANDECK_VIEW", v); },
            s if !s.starts_with("--") => open = Some(PathBuf::from(s)),
            _ => {}
        }
    }
    let mut viewport = egui::ViewportBuilder::default().with_title("PlanDeck").with_inner_size([1440.0, 880.0]).with_min_inner_size([800.0, 500.0]);
    #[cfg(target_os = "macos")] let icon_png: &[u8] = include_bytes!("../assets/icon/plandeck-macos.png");
    #[cfg(not(target_os = "macos"))] let icon_png: &[u8] = include_bytes!("../assets/icon/plandeck-icon.png");
    if let Ok(icon) = eframe::icon_data::from_png_bytes(icon_png) { viewport = viewport.with_icon(icon); }
    #[cfg(target_os = "macos")] { viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false); }
    let bg_shot = shot.is_some() && std::env::var_os("PLANDECK_SHOT_FOREGROUND").is_none();
    if bg_shot {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")] { viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom); }
    }
    let mut options = eframe::NativeOptions { viewport, run_and_return: false, ..Default::default() };
    #[cfg(target_os = "macos")]
    if bg_shot {
        options.event_loop_builder = Some(Box::new(|b| { use winit::platform::macos::EventLoopBuilderExtMacOS; b.with_activate_ignoring_other_apps(false); }));
    }
    #[cfg(target_os = "macos")] macos_open::install();
    eframe::run_native("PlanDeck", options, Box::new(move |cc| Ok(Box::new(app::PlanApp::new(cc, open, shot)))))
}

#[cfg(target_os = "windows")]
fn attach_console() {
    #[link(name = "kernel32")] extern "system" { fn AttachConsole(pid: u32) -> i32; }
    unsafe { AttachConsole(u32::MAX); }
}
#[cfg(not(any(target_os = "windows", target_arch = "wasm32")))]
fn attach_console() {}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;
    eframe::WebLogger::init(log::LevelFilter::Warn).ok();
    std::panic::set_hook(Box::new(|info| {
        let Some(note) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("loading")) else { return };
        let why = info.payload().downcast_ref::<String>().map(String::as_str).or_else(|| info.payload().downcast_ref::<&str>().copied()).unwrap_or("");
        let why: String = why.chars().map(|c| if matches!(c, '<' | '>' | '&' | '"') { ' ' } else { c }).take(300).collect();
        note.set_inner_html(&format!("<p><b>PlanDeck stopped because of a bug.</b></p><p>Reload the page to go on. An unsaved plan is offered again from the copy kept every few seconds.</p><p><code>{why}</code></p>"));
        let _ = note.remove_attribute("hidden");
    }));
    wasm_bindgen_futures::spawn_local(async {
        let doc = web_sys::window().and_then(|w| w.document()).expect("no page");
        let canvas = doc.get_element_by_id("plandeck").expect("no canvas").unchecked_into::<web_sys::HtmlCanvasElement>();
        touch::ignore_finger_pointer_events();
        let res = eframe::WebRunner::new().start(canvas, eframe::WebOptions::default(), Box::new(|cc| Ok(Box::new(app::PlanApp::new(cc, None, None))))).await;
        if let Some(el) = doc.get_element_by_id("loading") {
            match res { Ok(()) => drop(el.set_attribute("hidden", "")), Err(e) => el.set_inner_html(&format!("<p>PlanDeck couldn't start in this browser.</p><p><code>{e:?}</code></p>")) }
        }
    });
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn commands_win_over_files_unless_given_as_a_path() {
        for (a, want) in [("mcp", Some("mcp")), ("--diff", Some("diff")), ("-h", Some("help")), ("./mcp", None), ("mcp.mpp", None), ("plan.mpp", None), ("nope", None)] {
            assert_eq!(command_of(a), want);
        }
    }
}
