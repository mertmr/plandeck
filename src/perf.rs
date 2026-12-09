//! Timings on a large plan: scheduling, edits, files and drawing each view. Not run with the
//! other tests; `cargo test --release perf -- --ignored --nocapture` prints them.

use crate::app::{PlanApp, View};
use crate::model::*;
use chrono::NaiveDate;
use std::time::{Duration, Instant};

/// `phases` phases of 2 stages of 12 tasks: links along each stage, stage 2 after stage 1,
/// phases in ten streams one after another, 30 people with one or two of them on each task.
pub fn big_plan(phases: usize) -> Project {
    let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 1, 5).unwrap());
    for k in 0..30 {
        let u = p.alloc_res_uid();
        p.resources.push(Resource::new(u, &format!("Person {k}")));
    }
    let res: Vec<u32> = p.resources.iter().map(|r| r.uid).collect();
    let mut phase_uids: Vec<u32> = vec![];
    let mut n = 0usize;
    let mut done = vec![];
    for ph in 0..phases {
        let uid = p.alloc_uid();
        let mut t = Task::new(uid, &format!("Phase {ph}"), 0);
        t.level = 1;
        // ten streams of phases side by side
        if let Some(&pp) = phase_uids.get(ph.wrapping_sub(10)) {
            t.preds.push(Link { pred: pp, kind: LinkType::FS, lag: 0 });
        }
        phase_uids.push(uid);
        p.tasks.push(t);
        let mut prev: Option<u32> = None;
        for st in 0..2 {
            let su = p.alloc_uid();
            let mut s = Task::new(su, &format!("Stage {ph}.{st}"), 0);
            s.level = 2;
            p.tasks.push(s);
            for k in 0..12 {
                n += 1;
                let u = p.alloc_uid();
                let days = if k == 11 { 0 } else { 1 + (n * 7 % 9) as i64 };
                let mut t = Task::new(u, &format!("Task {ph}.{st}.{k} build the thing"), days * DAY_MIN);
                t.level = 3;
                if let Some(pr) = prev {
                    t.preds.push(Link { pred: pr, kind: LinkType::FS, lag: 0 });
                }
                if n % 17 == 0 {
                    t.notes = "Check with the supplier first".into();
                }
                prev = Some(u);
                p.tasks.push(t);
                let i = p.tasks.len() - 1;
                let mut who = vec![(res[n % res.len()], 1.0)];
                if n % 3 == 0 {
                    who.push((res[(n * 7 + 3) % res.len()], 0.5));
                }
                p.set_assignments(i, &who);
                done.push((i, if ph < phases / 3 { 100 } else if ph < phases / 2 { 50 } else { 0 }));
            }
        }
    }
    p.normalize_levels();
    p.schedule();
    p.set_baseline();
    for (i, pct) in done {
        p.set_percent(i, pct);
    }
    p.schedule();
    p
}

/// The fastest and the median of `reps` runs (the machine's other work only ever adds time).
fn time<T>(label: &str, reps: u32, mut f: impl FnMut() -> T) -> Duration {
    let mut runs: Vec<Duration> = (0..reps.max(1))
        .map(|_| {
            let t0 = Instant::now();
            std::hint::black_box(f());
            t0.elapsed()
        })
        .collect();
    runs.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!("{label:<34} {:>9.2} ms  (median {:.2})", ms(runs[0]), ms(runs[runs.len() / 2]));
    runs[0]
}

fn input(ctx_time: f64) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
        time: Some(ctx_time),
        ..Default::default()
    }
}

#[test]
#[ignore]
fn perf() {
    let phases: usize = std::env::var("PERF_PHASES").ok().and_then(|s| s.parse().ok()).unwrap_or(200);
    let plan = big_plan(phases);
    println!("\n{} tasks, {} resources", plan.tasks.len(), plan.resources.len());

    // ---- model ----
    let mut p = plan.clone();
    time("schedule", 15, || p.schedule());
    time("clone (undo checkpoint)", 5, || plan.clone());
    time("rollup_cost_work", 5, || plan.rollup_cost_work());
    time("wbs_numbers", 5, || plan.wbs_numbers());
    let last = plan.tasks.last().unwrap().uid;
    time("creates_cycle", 5, || plan.creates_cycle(last, plan.tasks[2].uid));
    time("pred_text x all", 3, || {
        let rows = plan.rows_by_uid();
        plan.tasks.iter().map(|t| plan.pred_text_in(t, &rows)).collect::<Vec<_>>()
    });
    let rows = plan.rows_by_uid();
    assert!(plan.tasks.iter().all(|t| plan.pred_text(t) == plan.pred_text_in(t, &rows)));
    time("resource_names x all", 1, || plan.tasks.iter().map(|t| plan.resource_names(t)).collect::<Vec<_>>());

    time("workload::compute", 5, || crate::workload::compute(&plan));
    time("workload::inputs_key", 5, || crate::workload::inputs_key(&plan));
    let wl = crate::workload::compute(&plan);
    let digest: String = wl.people.iter().map(|p| format!("{}:{:.6}:{:.6}:{:?};", p.uid, p.total, p.capacity_total, p.tasks.iter().map(|t| t.len()).sum::<usize>())).collect();
    let h = digest.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    println!("workload digest {h:016x} ({} weeks)", wl.weeks.len());

    // ---- files ----
    let xml = crate::xmlio::write_mspdi(&plan);
    time("write xml", 3, || crate::xmlio::write_mspdi(&plan));
    time("read xml", 5, || crate::xmlio::read_mspdi(&xml, "big").unwrap());
    let mpx = crate::mpx::write_mpx(&plan);
    time("write mpx", 3, || crate::mpx::write_mpx(&plan));
    time("read mpx", 5, || crate::mpx::read_mpx(&mpx, "big").unwrap());
    let mpp = crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &plan);
    match mpp {
        Ok(bytes) => {
            time("build mpp", 1, || crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &plan).unwrap());
            time("read mpp", 1, || crate::mpp::read_mpp_bytes(bytes.clone(), "big").unwrap());
            // saving back into the file it came from, after a change
            let base = crate::mpp::read_mpp_bytes(bytes.clone(), "big").unwrap();
            let mut cur = base.clone();
            cur.tasks[10].duration += DAY_MIN;
            cur.schedule();
            time("unsupported_changes", 3, || crate::mppwrite::unsupported_changes(&base, &cur));
            time("save into original mpp", 3, || crate::mppwrite::write_mpp_bytes(bytes.clone(), &base, &cur).unwrap());
        }
        Err(e) => println!("build mpp failed: {e:?}"),
    }

    // ---- frames ----
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let shot = std::env::temp_dir().join("plandeck-perf-unused.png");
    // made as for a screenshot (so no update checks start), then drawn as normal
    let mut app = PlanApp::new(&cc, None, Some(shot));
    app.shot = None;
    app.proj = plan.clone();
    app.reset_view_for_project();
    app.sel = vec![10];
    let mut frame = eframe::Frame::_new_kittest();
    let mut clock = 0.0;
    let views = [
        ("Grid", View::Grid),
        ("Gantt", View::Gantt),
        ("Tracking", View::Tracking),
        ("TaskSheet", View::TaskSheet),
        ("Board", View::Board),
        ("Resources", View::Resources),
        ("Workload", View::Workload),
        ("Network", View::Network),
        ("Calendar", View::Calendar),
    ];
    for (name, v) in views {
        app.view = v;
        // settle (fonts, layout caches), then measure steady-state frames
        for _ in 0..3 {
            clock += 0.016;
            ctx.run_ui(input(clock), |ui| eframe::App::ui(&mut app, ui, &mut frame)).textures_delta.clear();
        }
        let mut shapes = 0;
        let mut tess = Duration::MAX;
        let mut repaint = Duration::ZERO;
        time(&format!("frame {name}"), 25, || {
            clock += 0.016;
            let out = ctx.run_ui(input(clock), |ui| eframe::App::ui(&mut app, ui, &mut frame));
            shapes = out.shapes.len();
            repaint = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay).unwrap_or(Duration::MAX);
            let t0 = Instant::now();
            std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
            tess = tess.min(t0.elapsed());
        });
        println!("{:<34} {:>9.2} ms  tessellate, {shapes} shapes, next repaint {repaint:?}", "", tess.as_secs_f64() * 1000.0);
    }

    // ---- an edit: what typing a new duration costs ----
    app.view = View::Grid;
    time("edit (checkpoint + changed)", 15, || {
        app.checkpoint();
        app.proj.tasks[10].duration += DAY_MIN;
        app.changed();
    });
}

