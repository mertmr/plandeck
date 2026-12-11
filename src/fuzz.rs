//! Fuzzing damaged/hostile inputs across every format, insight and view.

use crate::forecast::Rng;
use crate::model::*;
use chrono::NaiveDate;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

fn below(rng: &mut Rng, n: usize) -> usize { if n == 0 { 0 } else { (rng.next_u64() % n as u64) as usize } }
fn chance(rng: &mut Rng, one_in: usize) -> bool { below(rng, one_in) == 0 }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind { Mpp, Mpx, Xml, Csv, Native, Link }
const KINDS: [Kind; 6] = [Kind::Mpp, Kind::Mpx, Kind::Xml, Kind::Csv, Kind::Native, Kind::Link];
const INTERESTING32: [u32; 12] = [0, 1, 0x7F, 0x80, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF, 0x0001_0000];
const TOKENS: &[&str] = &[
    "-1", "0", "99999999999999999999", "-9223372036854775808", "9223372036854775807", "4294967295", "1e308", "NaN", "inf", "-0",
    "PT99999999H0M0S", "P-1D", "9999-12-31T23:59:59", "0000-01-01T00:00:00", "1899-12-30", "&amp;", "&#0;", "&#xFFFFFF;",
    "<", ">", "\"", ",", "\t", "\r\n", "\0", "\u{FEFF}", "é", "😀", "%", "100%", "999%", "-50%", "FS", "XX", "e", "ed", "emo",
    "<![CDATA[", "<!--", "]]>", "<?xml", "&", ";", "\\", "{", "}", "[", "]", ":", "null", "true",
];

fn seeds() -> Vec<(Kind, Vec<u8>)> {
    let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
    p.schedule();
    vec![
        (Kind::Xml, include_bytes!("../tests/fixtures/sample.xml").to_vec()),
        (Kind::Xml, include_bytes!("../tests/fixtures/golden/sample.xml").to_vec()),
        (Kind::Mpx, include_bytes!("../tests/fixtures/golden/sample.mpx").to_vec()),
        (Kind::Csv, include_bytes!("../tests/fixtures/golden/sample.csv").to_vec()),
        (Kind::Mpp, include_bytes!("../assets/new-project.mpp").to_vec()),
        (Kind::Xml, crate::xmlio::write_mspdi(&p).into_bytes()),
        (Kind::Mpx, crate::mpx::write_mpx_bytes(&p).unwrap()),
        (Kind::Csv, crate::xmlio::write_csv(&p).into_bytes()),
        (Kind::Mpp, crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p).unwrap()),
        (Kind::Native, serde_json::to_vec_pretty(&p).unwrap()),
        (Kind::Link, crate::share::link(&p, crate::share::WEB_APP).unwrap().into_bytes()),
    ]
}

fn mutate_bytes(rng: &mut Rng, data: &mut Vec<u8>, other: &[u8]) {
    for _ in 0..1 + below(rng, 8) {
        let len = data.len();
        match below(rng, 10) {
            0 if len > 0 => { let i = below(rng, len); data[i] ^= 1 << below(rng, 8); }
            1 if len > 0 => { let i = below(rng, len); data[i] = rng.next_u64() as u8; }
            2 if len >= 4 => {
                let i = below(rng, len - 3);
                let mut v = INTERESTING32[below(rng, INTERESTING32.len())];
                if !chance(rng, 2) { v = v.wrapping_add(below(rng, 16) as u32).wrapping_sub(8); }
                if chance(rng, 3) { data[i..i + 2].copy_from_slice(&(v as u16).to_le_bytes()); } else { data[i..i + 4].copy_from_slice(&v.to_le_bytes()); }
            }
            3 if len > 0 => { let i = below(rng, len); let l = (1 + below(rng, 64)).min(len - i); data.drain(i..i + l); }
            4 if len > 0 => {
                let (i, at) = (below(rng, len), below(rng, len + 1));
                let chunk = data[i..i + (1 + below(rng, 256)).min(len - i)].to_vec();
                let most = if chance(rng, 8) { 2000 } else { 4 };
                let times = 1 + below(rng, most);
                for _ in 0..times { data.splice(at..at, chunk.iter().copied()); }
            }
            5 => data.truncate(below(rng, len + 1)),
            6 if !other.is_empty() => {
                let (i, at) = (below(rng, other.len()), below(rng, len + 1));
                let l = (1 + below(rng, 512)).min(other.len() - i);
                data.splice(at..at, other[i..i + l].iter().copied());
            }
            7 if len > 0 => {
                let (t, at) = (TOKENS[below(rng, TOKENS.len())].as_bytes(), below(rng, len + 1));
                let mut end = at;
                if chance(rng, 2) && at < len {
                    while end < len && end - at < 24 && (data[end].is_ascii_alphanumeric() || matches!(data[end], b'.' | b'-')) { end += 1; }
                }
                data.splice(at..end, t.iter().copied());
            }
            8 if len > 1 => { let (a, b) = (below(rng, len), below(rng, len)); data.swap(a, b); }
            _ if len > 0 => { let i = below(rng, len); data[i] = data[i].wrapping_add(1 + below(rng, 3) as u8); }
            _ => {}
        }
    }
    data.truncate(8 << 20);
}

fn nasty_value(rng: &mut Rng, was: &serde_json::Value) -> serde_json::Value {
    use serde_json::{json, Value};
    match was {
        Value::Number(_) => match below(rng, 14) {
            0 => json!(0), 1 => json!(-1), 2 => json!(i64::MAX), 3 => json!(i64::MIN), 4 => json!(u32::MAX),
            5 => json!(u64::MAX), 6 => json!(1e300), 7 => json!(-1e300), 8 => json!(0.5), 9 => json!(i32::MAX),
            10 => json!(255), 11 => json!(1 + below(rng, 100_000)), 12 => json!(-(below(rng, 100_000) as i64)),
            _ => json!(rng.next_u64() as i64 >> below(rng, 64)),
        },
        Value::String(s) => if s.len() >= 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
            const YEARS: [&str; 9] = ["0001", "1900", "1600", "2200", "9999", "+262142", "-262143", "0000", "1970"];
            let mut t = format!("{}{}", YEARS[below(rng, YEARS.len())], &s[4..]);
            if chance(rng, 3) && t.len() > 12 { t.replace_range(t.len() - 3.., ":59"); }
            Value::String(t)
        } else {
            const OPTS: [&str; 15] = ["", " ", "\0", "Number99", "Text0", "Flag21", "Start10", "Duration3", "Cost11", "Date11", "😀\u{202E}", "\r\n\r\n", "Grid", "name", "uid"];
            let k = below(rng, OPTS.len() + 1);
            Value::String(if k == OPTS.len() { "x".repeat(10_000) } else { OPTS[k].into() })
        },
        Value::Bool(b) => Value::Bool(!b),
        Value::Array(a) => {
            let mut a = a.clone();
            match below(rng, 4) {
                0 => a.clear(),
                1 if !a.is_empty() => {
                    let e = a[below(rng, a.len())].clone();
                    let most = if chance(rng, 10) { 3000 } else { 5 };
                    for _ in 0..1 + below(rng, most) { a.push(e.clone()); }
                }
                2 if !a.is_empty() => { a.remove(below(rng, a.len())); }
                _ => a.reverse(),
            }
            Value::Array(a)
        }
        Value::Null => if chance(rng, 2) { json!(0) } else { json!("2026-03-02T08:00:00") },
        Value::Object(_) => Value::Null,
    }
}

fn walk_mut<'a>(v: &'a mut serde_json::Value, rng: &mut Rng, depth: usize) -> &'a mut serde_json::Value {
    let has_kids = match v { serde_json::Value::Array(a) => !a.is_empty(), serde_json::Value::Object(o) => !o.is_empty(), _ => false };
    if (depth > 0 && chance(rng, 4)) || !has_kids { return v; }
    match v {
        serde_json::Value::Array(a) => { let i = below(rng, a.len()); walk_mut(&mut a[i], rng, depth + 1) }
        serde_json::Value::Object(o) => { let i = below(rng, o.len()); walk_mut(o.values_mut().nth(i).unwrap(), rng, depth + 1) }
        _ => unreachable!(),
    }
}

fn mutate_json(rng: &mut Rng, src: &[u8]) -> Option<Vec<u8>> {
    let mut v: serde_json::Value = serde_json::from_slice(src).ok()?;
    for _ in 0..1 + below(rng, 6) { let node = walk_mut(&mut v, rng, 0); *node = nasty_value(rng, node); }
    serde_json::to_vec(&v).ok()
}

fn open(kind: Kind, data: &[u8]) -> Result<Project, String> {
    match kind {
        Kind::Mpp => crate::mpp::read_mpp_bytes(data.to_vec(), "fuzz"),
        Kind::Mpx => crate::mpx::read_mpx_bytes(data, "fuzz"),
        Kind::Xml => crate::xmlio::read_mspdi(crate::files::decode_text(data).trim_start_matches('\u{feff}').trim_start(), "fuzz"),
        Kind::Csv => crate::csv::read_csv(&crate::files::decode_text(data), "fuzz"),
        Kind::Native => Project::from_json_bytes(data),
        Kind::Link => crate::share::open(&String::from_utf8_lossy(data)),
    }
}

fn run_steps(p: &Project, orig: Option<&[u8]>, mut run: impl FnMut(&'static str, &mut dyn FnMut())) {
    let today = NaiveDate::from_ymd_opt(2026, 4, 15).unwrap();
    let mut p = p.clone();
    run("schedule", &mut || { p.schedule(); let _ = (p.finish_date(), p.start_moment(), p.wbs_numbers()); });
    run("xml", &mut || { if let Ok(b) = crate::xmlio::read_mspdi(&crate::xmlio::write_mspdi(&p), "back") { let _ = crate::diff::compare(&p, &b); } });
    run("mpx", &mut || { if let Ok(b) = crate::mpx::write_mpx_bytes(&p) { let _ = crate::mpx::read_mpx_bytes(&b, "back"); } });
    run("csv", &mut || { let _ = crate::csv::read_csv(&crate::xmlio::write_csv(&p), "back"); });
    run("ical+dump+link", &mut || {
        let _ = (crate::ical::export(&p), crate::files::dump(&p));
        if let Ok(l) = crate::share::link(&p, crate::share::WEB_APP) { let _ = crate::share::open(&l); }
    });
    run("mpp", &mut || { if let Ok(b) = crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p) { let _ = crate::mpp::read_mpp_bytes(b, "back"); } });
    if let Some(orig) = orig {
        if let Ok(base) = crate::mpp::read_mpp_bytes(orig.to_vec(), "base") {
            run("mpp-original", &mut || { let _ = crate::mppbuild::build_mpp(crate::mppbuild::Template::Original(orig, &base), &p); });
            run("mpp-in-place", &mut || {
                let mut cur = base.clone();
                if let Some(t) = cur.tasks.iter_mut().find(|t| !t.summary) { t.duration += DAY_MIN; t.name.push('!'); }
                cur.schedule();
                if crate::mppwrite::unsupported_changes(&base, &cur).is_empty() { let _ = crate::mppwrite::write_mpp_bytes(orig.to_vec(), &base, &cur); }
            });
        }
    }
    let mut fc = None;
    run("forecast", &mut || { let f = crate::forecast::run(&p, 30, crate::forecast::Spread::Some, |_| true); let _ = f.percentile(80.0); fc = Some(f); });
    run("report", &mut || { let r = crate::report::Report::build(&p, Some((&p, "last week".into())), today, fc.as_ref()); let _ = (r.text(), r.pdf()); });
    run("workload", &mut || { let _ = crate::workload::compute(&p); });
    run("merge", &mut || {
        let mut ch = p.clone();
        if let Some(t) = ch.tasks.iter_mut().find(|t| !t.summary) { t.duration += DAY_MIN; t.percent = 50; }
        ch.schedule();
        let plan = crate::diff::plan_merge(Some(&p), &p, &ch);
        let _ = (plan.conflicts(), crate::diff::apply_merge(&p, &plan));
    });
    if p.tasks.len() <= 400 {
        run("rescue", &mut || { let r = crate::recovery::find(&p, &crate::recovery::default_goal(&p).as_of(today)); let _ = crate::recovery::text(&r, &p); });
    }
    run("quick-add", &mut || { let _ = crate::easy::parse_quick_add(&p, "Bake cake 2 days after Buy flour @Sam", today, None); });
}

fn draw_plan(ctx: &egui::Context, p: Project) {
    let mut app = crate::chart::test_app_in(ctx, p);
    app.sel = if app.proj.tasks.is_empty() { vec![] } else { vec![0] };
    let _ = app.issues();
    let (mut frame, mut clock) = (eframe::Frame::_new_kittest(), 0.0);
    for v in crate::perf::ALL_VIEWS {
        app.view = v;
        for _ in 0..2 {
            clock += 0.016;
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), time: Some(clock), ..Default::default() };
            ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut frame)).textures_delta.clear();
            if app.bug_at.is_some() {
                let text = match &app.dialog { Some(crate::dialogs::Dialog::Message { text, .. }) => text.clone(), _ => "a bug in a frame".into() };
                std::panic::resume_unwind(Box::new(text));
            }
        }
    }
}

thread_local! { static WHERE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }

fn guarded(stage: &'static str, f: impl FnOnce()) -> Result<(), (&'static str, String)> {
    WHERE.with(|w| *w.borrow_mut() = None);
    catch_unwind(AssertUnwindSafe(f)).map_err(|e| {
        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_string())).unwrap_or_default();
        (stage, format!("{}: {msg}", WHERE.with(|w| w.borrow().clone()).unwrap_or_default()))
    })
}

struct Outcome { findings: Vec<(&'static str, Kind, String, Vec<u8>)>, slow: Vec<(Kind, Duration, Vec<u8>)>, opened: usize }

fn fuzz(iters: usize, seed: u64, draw: bool) -> Outcome {
    let prev: std::sync::Arc<dyn Fn(&std::panic::PanicHookInfo) + Send + Sync> = std::panic::take_hook().into();
    let (me, others) = (std::thread::current().id(), prev.clone());
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() != me { return others(info); }
        WHERE.with(|w| *w.borrow_mut() = Some(info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default()));
    }));
    let seeds = seeds();
    let by_kind: [Vec<&Vec<u8>>; 6] = std::array::from_fn(|i| seeds.iter().filter(|(k, _)| *k == KINDS[i]).map(|(_, d)| d).collect());
    let (mut rng, ctx, scratch) = (Rng(seed), egui::Context::default(), std::env::temp_dir().join(format!("plandeck-fuzz-current-{seed}")));
    let (mut out, mut seen) = (Outcome { findings: vec![], slow: vec![], opened: 0 }, std::collections::HashSet::new());
    for n in 0..iters {
        let ki = n % KINDS.len();
        let (kind, pool) = (KINDS[ki], &by_kind[ki]);
        let (base, other) = (pool[below(&mut rng, pool.len())], &seeds[below(&mut rng, seeds.len())].1);
        let data = match kind {
            Kind::Native if !chance(&mut rng, 4) => mutate_json(&mut rng, base).unwrap_or_else(|| base.clone()),
            Kind::Link if !chance(&mut rng, 4) => {
                let json = std::str::from_utf8(base).ok().and_then(|s| crate::share::open(s).ok()).and_then(|p| serde_json::to_vec(&p).ok()).unwrap_or_default();
                crate::share::encode_json(&mutate_json(&mut rng, &json).unwrap_or(json), crate::share::WEB_APP).into_bytes()
            }
            _ => { let mut d = base.clone(); mutate_bytes(&mut rng, &mut d, other); d }
        };
        let _ = std::fs::write(&scratch, &data);
        let (t0, mut opened) = (Instant::now(), None);
        let mut failed = guarded("open", || opened = open(kind, &data).ok());
        if let Some(p) = &opened {
            out.opened += 1;
            let orig = (kind == Kind::Mpp).then_some(&data[..]);
            if failed.is_ok() { failed = guarded("use", || run_steps(p, orig, |_, f| f())); }
            if failed.is_ok() && draw { failed = guarded("draw", || draw_plan(&ctx, p.clone())); }
        }
        if let Err((stage, msg)) = failed {
            if seen.insert(format!("{stage} {}", msg.split(": ").next().unwrap_or(""))) { out.findings.push((stage, kind, msg, data)); }
        } else if t0.elapsed() > Duration::from_secs(3) {
            out.slow.push((kind, t0.elapsed(), data));
        }
    }
    std::panic::set_hook(Box::new(move |info| prev(info)));
    let _ = std::fs::remove_file(&scratch);
    out
}

fn report(o: &Outcome, iters: usize) -> String {
    let (dir, tag) = (std::env::temp_dir().join("plandeck-fuzz-findings"), std::process::id());
    let _ = std::fs::create_dir_all(&dir);
    let mut s = format!("{iters} inputs, {} opened\n", o.opened);
    let write = |tag_k: &str, i: usize, k: Kind, d: &[u8]| { let f = dir.join(format!("{tag_k}-{tag}-{i}-{k:?}").to_lowercase()); let _ = std::fs::write(&f, d); f };
    for (i, (stage, kind, msg, d)) in o.findings.iter().enumerate() { s += &format!("PANIC in {stage} ({kind:?}): {msg}\n    input: {}\n", write("panic", i, *kind, d).display()); }
    for (i, (k, t, d)) in o.slow.iter().enumerate() { s += &format!("SLOW ({k:?}) {:.1}s\n    input: {}\n", t.as_secs_f64(), write("slow", i, *k, d).display()); }
    s
}

fn env<T: std::str::FromStr>(k: &str, d: T) -> T { std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d) }

#[test]
fn short() {
    let iters = env("FUZZ_ITERS", 18usize);
    let o = fuzz(iters, env("FUZZ_SEED", 7u64), false);
    assert!(o.findings.is_empty(), "{}", report(&o, iters));
}

#[test]
#[ignore]
fn long() {
    let iters = env("FUZZ_ITERS", 5000usize);
    let o = fuzz(iters, env("FUZZ_SEED", 1u64), env("FUZZ_DRAW", 1u8) == 1);
    let r = report(&o, iters);
    println!("{r}");
    assert!(o.findings.is_empty() && o.slow.is_empty(), "{r}");
}

#[test]
#[ignore]
fn one() {
    let data = std::fs::read(std::env::var("FUZZ_FILE").expect("FUZZ_FILE")).unwrap();
    let kind = match std::env::var("FUZZ_KIND").unwrap_or_default().as_str() {
        "mpp" => Kind::Mpp, "mpx" => Kind::Mpx, "xml" => Kind::Xml, "csv" => Kind::Csv, "link" => Kind::Link, _ => Kind::Native,
    };
    let t = Instant::now();
    let p = open(kind, &data);
    println!("open {:?}: {:?}", t.elapsed(), p.as_ref().map(|p| (p.tasks.len(), p.resources.len(), p.calendars.len())).map_err(Clone::clone));
    let Ok(p) = p else { return };
    let only = std::env::var("FUZZ_STEP").ok();
    run_steps(&p, (kind == Kind::Mpp).then_some(data.as_slice()), |name, f| {
        if only.as_deref().is_none_or(|o| o == name || o == "everything") { let t = Instant::now(); f(); println!("{name} {:?}", t.elapsed()); }
    });
    if only.as_deref().is_none_or(|o| o == "draw") { let t = Instant::now(); draw_plan(&egui::Context::default(), p); println!("draw {:?}", t.elapsed()); }
}
