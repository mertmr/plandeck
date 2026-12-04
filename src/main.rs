#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod chart;
mod dialogs;
mod files;
mod gantt;
mod model;
mod modern;
mod mpp;
mod mppwrite;
mod grid;
mod icons;
mod shell;
mod theme;
mod update;
mod views;
mod xmlio;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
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
    // Check for saving into .mpp: open, make a few edits, save into a copy.
    if args.len() >= 4 && args[1] == "--mpp-edit-test" {
        let src = std::path::Path::new(&args[2]);
        let base = files::open_any(src).unwrap_or_else(|e| {
            eprintln!("ERROR: {e}");
            std::process::exit(1)
        });
        let mut p = base.clone();
        let leaf = p.tasks.iter().position(|t| !t.summary).unwrap_or(0);
        p.tasks[leaf].name = format!("{} (düzenlendi)", p.tasks[leaf].name);
        p.tasks[leaf].percent = 50;
        p.tasks[leaf].notes = "Not: çalışma güncellendi\nikinci satır".into();
        if let Some(t) = p.tasks.iter_mut().filter(|t| !t.summary).nth(3) {
            t.duration += 480;
        }
        if !p.custom_fields.is_empty() {
            p.set_custom_value(leaf, 0, "42.5".into());
        }
        if let Some(r) = p.resources.first_mut() {
            r.name = format!("{} Yeni", r.name);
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
    // The macOS app takes its icon from PlanDeck.icns in the bundle instead.
    #[cfg(not(target_os = "macos"))]
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon/plandeck-256.png")) {
        viewport = viewport.with_icon(icon);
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

    eframe::run_native("PlanDeck", options, Box::new(move |cc| Ok(Box::new(app::PlanApp::new(cc, open, shot)))))
}
