//! Benchmarks on a large plan (run with `cargo test --release perf -- --ignored --nocapture`).

use crate::app::View;
use crate::model::*;
use chrono::NaiveDate;
use std::time::{Duration, Instant};

pub(crate) const ALL_VIEWS: [View; 9] = [
    View::Grid, View::Gantt, View::Tracking, View::TaskSheet, View::Board,
    View::Resources, View::Workload, View::Network, View::Calendar,
];

pub fn big_plan(phases: usize) -> Project {
    let mut p = Project::new_blank(NaiveDate::from_ymd_opt(2026, 1, 5).unwrap());
    for k in 0..30 { let u = p.alloc_res_uid(); p.resources.push(Resource::new(u, &format!("Person {k}"))); }
    let res: Vec<u32> = p.resources.iter().map(|r| r.uid).collect();
    let (mut phase_uids, mut n, mut done) = (vec![], 0usize, vec![]);
    let push = |p: &mut Project, name: String, level: u32, days: i64, pred: Option<u32>| -> u32 {
        let u = p.alloc_uid();
        let preds = pred.map(|pr| Link { pred: pr, kind: LinkType::FS, lag: 0 }).into_iter().collect();
        p.tasks.push(Task { level, preds, ..Task::new(u, &name, days * DAY_MIN) });
        u
    };
    for ph in 0..phases {
        let uid = push(&mut p, format!("Phase {ph}"), 1, 0, phase_uids.get(ph.wrapping_sub(10)).copied());
        phase_uids.push(uid);
        let mut prev = None;
        for st in 0..2 {
            push(&mut p, format!("Stage {ph}.{st}"), 2, 0, None);
            for k in 0..12 {
                n += 1;
                let u = push(&mut p, format!("Task {ph}.{st}.{k} build the thing"), 3, if k == 11 { 0 } else { 1 + (n * 7 % 9) as i64 }, prev);
                let i = p.tasks.len() - 1;
                if n % 17 == 0 { p.tasks[i].notes = "Check with the supplier first".into(); }
                prev = Some(u);
                let mut who = vec![(res[n % res.len()], 1.0)];
                if n % 3 == 0 { who.push((res[(n * 7 + 3) % res.len()], 0.5)); }
                p.set_assignments(i, &who);
                done.push((i, if ph < phases / 3 { 100 } else if ph < phases / 2 { 50 } else { 0 }));
            }
        }
    }
    p.normalize_levels(); p.schedule(); p.set_baseline();
    for (i, pct) in done { p.set_percent(i, pct); }
    p.schedule();
    p
}

fn time<T>(label: &str, reps: u32, mut f: impl FnMut() -> T) -> T {
    let (mut runs, mut out) = (Vec::with_capacity(reps.max(1) as usize), None);
    for _ in 0..reps.max(1) {
        let t0 = Instant::now();
        out = Some(std::hint::black_box(f()));
        runs.push(t0.elapsed());
    }
    runs.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!("{label:<34} {:>9.2} ms  (median {:.2})", ms(runs[0]), ms(runs[runs.len() / 2]));
    out.unwrap()
}

#[test]
#[ignore]
fn perf() {
    let phases: usize = std::env::var("PERF_PHASES").ok().and_then(|s| s.parse().ok()).unwrap_or(200);
    let plan = big_plan(phases);
    println!("\n{} tasks, {} resources", plan.tasks.len(), plan.resources.len());

    let mut p = plan.clone();
    time("schedule", 15, || p.schedule());
    time("clone (undo checkpoint)", 5, || plan.clone());
    time("rollup_cost_work", 5, || plan.rollup_cost_work());
    time("wbs_numbers", 5, || plan.wbs_numbers());
    let last = plan.tasks.last().unwrap().uid;
    time("creates_cycle", 5, || plan.creates_cycle(last, plan.tasks[2].uid));
    let rows = plan.rows_by_uid();
    time("pred_text x all", 3, || { let r = plan.rows_by_uid(); plan.tasks.iter().map(|t| plan.pred_text_in(t, &r)).collect::<Vec<_>>() });
    assert!(plan.tasks.iter().all(|t| plan.pred_text(t) == plan.pred_text_in(t, &rows)));
    time("resource_names x all", 1, || plan.tasks.iter().map(|t| plan.resource_names(t)).collect::<Vec<_>>());

    let wl = time("workload::compute", 5, || crate::workload::compute(&plan));
    time("workload::inputs_key", 5, || crate::workload::inputs_key(&plan));
    let digest: String = wl.people.iter().map(|p| format!("{}:{:.6}:{:.6}:{:?};", p.uid, p.total, p.capacity_total, p.tasks.iter().map(Vec::len).sum::<usize>())).collect();
    let h = digest.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    println!("workload digest {h:016x} ({} weeks)", wl.weeks.len());

    let xml = time("write xml", 3, || crate::xmlio::write_mspdi(&plan));
    time("read xml", 5, || crate::xmlio::read_mspdi(&xml, "big").unwrap());
    let mpx = time("write mpx", 3, || crate::mpx::write_mpx(&plan));
    time("read mpx", 5, || crate::mpx::read_mpx(&mpx, "big").unwrap());
    match crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &plan) {
        Ok(bytes) => {
            time("build mpp", 1, || crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &plan).unwrap());
            let base = time("read mpp", 1, || crate::mpp::read_mpp_bytes(bytes.clone(), "big").unwrap());
            let mut cur = base.clone();
            cur.tasks[10].duration += DAY_MIN;
            cur.schedule();
            time("unsupported_changes", 3, || crate::mppwrite::unsupported_changes(&base, &cur));
            time("save into original mpp", 3, || crate::mppwrite::write_mpp_bytes(bytes.clone(), &base, &cur).unwrap());
        }
        Err(e) => println!("build mpp failed: {e:?}"),
    }

    let ctx = egui::Context::default();
    let mut app = crate::chart::test_app_in(&ctx, plan);
    app.sel = vec![10];
    let (mut frame, mut clock) = (eframe::Frame::_new_kittest(), 0.0);
    let inp = |t| egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))), time: Some(t), ..Default::default() };
    for v in ALL_VIEWS {
        app.view = v;
        for _ in 0..3 { clock += 0.016; ctx.run_ui(inp(clock), |ui| eframe::App::ui(&mut app, ui, &mut frame)).textures_delta.clear(); }
        let (mut shapes, mut tess, mut repaint) = (0, Duration::MAX, Duration::ZERO);
        time(&format!("frame {v:?}"), 25, || {
            clock += 0.016;
            let out = ctx.run_ui(inp(clock), |ui| eframe::App::ui(&mut app, ui, &mut frame));
            shapes = out.shapes.len();
            repaint = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
            let t0 = Instant::now();
            std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
            tess = tess.min(t0.elapsed());
        });
        println!("{:<34} {:>9.2} ms  tessellate, {shapes} shapes, next repaint {repaint:?}", "", tess.as_secs_f64() * 1000.0);
    }
    app.view = View::Grid;
    time("edit (checkpoint + changed)", 15, || { app.checkpoint(); app.proj.tasks[10].duration += DAY_MIN; app.changed(); });
}

#[test]
#[ignore]
fn insights_on_a_big_plan() {
    let sizes: Vec<usize> = std::env::var("PHASES").ok().map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![10, 50, 200]);
    for phases in sizes {
        let mut p = big_plan(phases);
        p.schedule();
        let fc = time("forecast", 1, || crate::forecast::run(&p, crate::forecast::RUNS, crate::forecast::Spread::Some, |_| true));
        let goal = crate::recovery::Goal::project_by(&p, p.finish_date().date() - chrono::Duration::days(10));
        let mut r = time("rescue find", 1, || crate::recovery::find(&p, &goal));
        time("rescue odds", 1, || crate::recovery::add_odds(&p, &mut r, crate::recovery::ODDS_RUNS, |_| {}));
        println!("{} tasks: p80 {}, {} tries, {} options", p.tasks.len(), fc.percentile(80.0), r.tried, r.fixes.len());
    }
}
