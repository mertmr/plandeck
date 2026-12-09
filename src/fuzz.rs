//! Damaged and hostile inputs: every way a plan gets in (.mpp, .mpx, Project XML, CSV,
//! .plandeck, share links) fed mutated copies of real files, and every plan that opens is then
//! scheduled, saved in each format, reported on, forecast and drawn in each view, as opening it
//! in the app would. Nothing may panic or take long.
//!
//! A short run is part of `cargo test`. A long one isn't:
//! `FUZZ_ITERS=20000 cargo test --release fuzz::long -- --ignored --nocapture`
//! (`FUZZ_SEED` picks another sequence; `FUZZ_DRAW=0` skips drawing; the input being tried is
//! kept in `$TMPDIR/plandeck-fuzz-current-<seed>`, so one that hangs or aborts can be found).

use crate::model::*;
use chrono::NaiveDate;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Mpp,
    Mpx,
    Xml,
    Csv,
    Native,
    Link,
}

const KINDS: [Kind; 6] = [Kind::Mpp, Kind::Mpx, Kind::Xml, Kind::Csv, Kind::Native, Kind::Link];

/// A plan with something of everything: summaries, links of each type with lags, people,
/// constraints, deadlines, progress, a baseline, notes, custom fields and a second calendar.
fn rich_plan() -> Project {
    let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
    p.schedule();
    p
}

/// Real files of each kind to start from.
fn seeds() -> Vec<(Kind, Vec<u8>)> {
    let p = rich_plan();
    let mut out = vec![];
    let fixtures = [
        (Kind::Xml, include_bytes!("../tests/fixtures/sample.xml").to_vec()),
        (Kind::Xml, include_bytes!("../tests/fixtures/golden/sample.xml").to_vec()),
        (Kind::Mpx, include_bytes!("../tests/fixtures/golden/sample.mpx").to_vec()),
        (Kind::Csv, include_bytes!("../tests/fixtures/golden/sample.csv").to_vec()),
        (Kind::Mpp, include_bytes!("../assets/new-project.mpp").to_vec()),
    ];
    out.extend(fixtures);
    out.push((Kind::Xml, crate::xmlio::write_mspdi(&p).into_bytes()));
    out.push((Kind::Mpx, crate::mpx::write_mpx_bytes(&p).unwrap()));
    out.push((Kind::Csv, crate::xmlio::write_csv(&p).into_bytes()));
    out.push((Kind::Mpp, crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p).unwrap()));
    out.push((Kind::Native, serde_json::to_vec_pretty(&p).unwrap()));
    out.push((Kind::Link, crate::share::link(&p, crate::share::WEB_APP).unwrap().into_bytes()));
    out
}

// ---------------------------------------------------------------------------
// Mutations
// ---------------------------------------------------------------------------

const INTERESTING32: [u32; 12] = [0, 1, 0x7F, 0x80, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF, 0x0001_0000];

/// Byte-level damage: flips, interesting values, cuts, copies and splices.
fn mutate_bytes(rng: &mut Rng, data: &mut Vec<u8>, other: &[u8]) {
    let n = 1 + rng.below(8);
    for _ in 0..n {
        let len = data.len();
        match rng.below(10) {
            0 if len > 0 => {
                let i = rng.below(len);
                data[i] ^= 1 << rng.below(8);
            }
            1 if len > 0 => {
                let i = rng.below(len);
                data[i] = rng.next() as u8;
            }
            2 if len >= 4 => {
                // a length, offset or count in a binary file
                let i = rng.below(len - 3);
                let v = INTERESTING32[rng.below(INTERESTING32.len())];
                let v = if rng.chance(2) { v } else { v.wrapping_add(rng.below(16) as u32).wrapping_sub(8) };
                if rng.chance(3) {
                    data[i..i + 2].copy_from_slice(&(v as u16).to_le_bytes());
                } else {
                    data[i..i + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            3 if len > 0 => {
                let i = rng.below(len);
                let l = (1 + rng.below(64)).min(len - i);
                data.drain(i..i + l);
            }
            4 if len > 0 => {
                // repeat a stretch (deep nesting, many records)
                let i = rng.below(len);
                let l = (1 + rng.below(256)).min(len - i);
                let chunk = data[i..i + l].to_vec();
                let most = if rng.chance(8) { 2000 } else { 4 };
                let times = 1 + rng.below(most);
                let at = rng.below(len + 1);
                for _ in 0..times {
                    data.splice(at..at, chunk.iter().copied());
                }
            }
            5 => data.truncate(rng.below(len + 1)),
            6 if !other.is_empty() => {
                let i = rng.below(other.len());
                let l = (1 + rng.below(512)).min(other.len() - i);
                let at = rng.below(len + 1);
                data.splice(at..at, other[i..i + l].iter().copied());
            }
            7 if len > 0 => {
                // a text token from a nasty list
                const TOKENS: &[&str] = &[
                    "-1", "0", "99999999999999999999", "-9223372036854775808", "9223372036854775807", "4294967295", "1e308", "NaN", "inf",
                    "-0", "PT99999999H0M0S", "P-1D", "9999-12-31T23:59:59", "0000-01-01T00:00:00", "1899-12-30", "&amp;", "&#0;", "&#xFFFFFF;",
                    "<", ">", "\"", ",", "\t", "\r\n", "\u{0}", "\u{FEFF}", "é", "😀", "%", "100%", "999%", "-50%", "FS", "XX", "e", "ed", "emo",
                    "<![CDATA[", "<!--", "]]>", "<?xml", "&", ";", "\\", "{", "}", "[", "]", ":", "null", "true",
                ];
                let t = TOKENS[rng.below(TOKENS.len())].as_bytes();
                let at = rng.below(len + 1);
                if rng.chance(2) && at < len {
                    // replace a number-ish run
                    let mut end = at;
                    while end < len && end - at < 24 && (data[end].is_ascii_alphanumeric() || data[end] == b'.' || data[end] == b'-') {
                        end += 1;
                    }
                    data.splice(at..end, t.iter().copied());
                } else {
                    data.splice(at..at, t.iter().copied());
                }
            }
            8 if len > 1 => {
                let a = rng.below(len);
                let b = rng.below(len);
                data.swap(a, b);
            }
            _ => {
                if len > 0 {
                    let i = rng.below(len);
                    data[i] = data[i].wrapping_add(1 + rng.below(3) as u8);
                }
            }
        }
    }
    data.truncate(8 << 20);
}

/// Values a hand-edited or hostile .plandeck file or share link could hold.
fn nasty_value(rng: &mut Rng, was: &serde_json::Value) -> serde_json::Value {
    use serde_json::{json, Value};
    match was {
        Value::Number(_) => match rng.below(14) {
            0 => json!(0),
            1 => json!(-1),
            2 => json!(i64::MAX),
            3 => json!(i64::MIN),
            4 => json!(u32::MAX),
            5 => json!(u64::MAX),
            6 => json!(1e300),
            7 => json!(-1e300),
            8 => json!(0.5),
            9 => json!(i32::MAX),
            10 => json!(255),
            11 => json!(1 + rng.below(100_000)),
            12 => json!(-(rng.below(100_000) as i64)),
            _ => json!(rng.next() as i64 >> rng.below(64)),
        },
        Value::String(s) => {
            // dates stay dates, so the file still parses and the extreme date gets through
            if s.len() >= 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
                let years = ["0001", "1900", "1600", "2200", "9999", "+262142", "-262143", "0000", "1970"];
                let y = years[rng.below(years.len())];
                let mut t = format!("{y}{}", &s[4..]);
                if rng.chance(3) && t.len() > 12 {
                    t.replace_range(t.len() - 3.., ":59");
                }
                Value::String(t)
            } else {
                let opts = ["", " ", "\u{0}", "Number99", "Text0", "Flag21", "Start10", "Duration3", "Cost11", "Date11", "x".repeat(10_000).leak(), "😀\u{202E}", "\r\n\r\n", "Grid", "name", "uid"];
                Value::String(opts[rng.below(opts.len())].into())
            }
        }
        Value::Bool(b) => Value::Bool(!b),
        Value::Array(a) => {
            let mut a = a.clone();
            match rng.below(4) {
                0 => a.clear(),
                1 if !a.is_empty() => {
                    // many copies of one entry: repeated uids, many links
                    let e = a[rng.below(a.len())].clone();
                    let most = if rng.chance(10) { 3000 } else { 5 };
                    for _ in 0..1 + rng.below(most) {
                        a.push(e.clone());
                    }
                }
                2 if !a.is_empty() => {
                    a.remove(rng.below(a.len()));
                }
                _ => a.reverse(),
            }
            Value::Array(a)
        }
        Value::Null => {
            if rng.chance(2) {
                json!(0)
            } else {
                json!("2026-03-02T08:00:00")
            }
        }
        Value::Object(_) => Value::Null,
    }
}

fn walk_mut<'a>(v: &'a mut serde_json::Value, rng: &mut Rng, depth: usize) -> &'a mut serde_json::Value {
    use serde_json::Value;
    let stop = depth > 0 && rng.chance(4);
    let has_kids = match v {
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => false,
    };
    if stop || !has_kids {
        return v;
    }
    match v {
        Value::Array(a) => {
            let i = rng.below(a.len());
            walk_mut(&mut a[i], rng, depth + 1)
        }
        Value::Object(o) => {
            let i = rng.below(o.len());
            let k = o.keys().nth(i).unwrap().clone();
            walk_mut(o.get_mut(&k).unwrap(), rng, depth + 1)
        }
        _ => unreachable!(),
    }
}

/// Valid JSON with damaged values, so it reaches the scheduler instead of being refused.
fn mutate_json(rng: &mut Rng, src: &[u8]) -> Option<Vec<u8>> {
    let mut v: serde_json::Value = serde_json::from_slice(src).ok()?;
    for _ in 0..1 + rng.below(6) {
        let node = walk_mut(&mut v, rng, 0);
        let new = nasty_value(rng, node);
        *node = new;
    }
    serde_json::to_vec(&v).ok()
}

fn to_link(json: &[u8]) -> Vec<u8> {
    // as share::link writes it, without a round trip through Project
    let packed = miniz_oxide::deflate::compress_to_vec(json, 6);
    let mut s = String::from("https://mertmr.github.io/plandeck/#plan=");
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    for chunk in packed.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..chunk.len() + 1 {
            s.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    s.into_bytes()
}

fn native_json_of_link(link: &[u8]) -> Option<Vec<u8>> {
    let p = crate::share::open(std::str::from_utf8(link).ok()?).ok()?;
    serde_json::to_vec(&p).ok()
}

// ---------------------------------------------------------------------------
// Running an input
// ---------------------------------------------------------------------------

fn open(kind: Kind, data: &[u8]) -> Result<Project, String> {
    match kind {
        Kind::Mpp => crate::mpp::read_mpp_bytes(data.to_vec(), "fuzz"),
        Kind::Mpx => crate::mpx::read_mpx_bytes(data, "fuzz"),
        Kind::Xml => {
            let text = crate::files::decode_text(data);
            crate::xmlio::read_mspdi(text.trim_start_matches('\u{feff}').trim_start(), "fuzz")
        }
        Kind::Csv => crate::csv::read_csv(&crate::files::decode_text(data), "fuzz"),
        Kind::Native => {
            let mut p: Project = serde_json::from_slice(data).map_err(|e| e.to_string())?;
            p.normalize_levels();
            p.after_load();
            Ok(p)
        }
        Kind::Link => crate::share::open(&String::from_utf8_lossy(data)),
    }
}

/// What the app does with a plan once it's open, short of the window.
fn use_plan(p: &Project, original_mpp: Option<&[u8]>) {
    let today = NaiveDate::from_ymd_opt(2026, 4, 15).unwrap();
    let mut p = p.clone();
    p.schedule();
    let _ = p.finish_date();
    let _ = p.start_moment();
    let _ = p.wbs_numbers();

    // saving in every format, and opening what was saved
    let xml = crate::xmlio::write_mspdi(&p);
    if let Ok(back) = crate::xmlio::read_mspdi(&xml, "back") {
        let _ = crate::diff::compare(&p, &back);
    }
    if let Ok(mpx) = crate::mpx::write_mpx_bytes(&p) {
        let _ = crate::mpx::read_mpx_bytes(&mpx, "back");
    }
    let csv = crate::xmlio::write_csv(&p);
    let _ = crate::csv::read_csv(&csv, "back");
    let _ = crate::ical::export(&p);
    let _ = crate::files::dump(&p);
    if let Ok(link) = crate::share::link(&p, crate::share::WEB_APP) {
        let _ = crate::share::open(&link);
    }
    if let Ok(b) = crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p) {
        let _ = crate::mpp::read_mpp_bytes(b, "back");
    }
    if let Some(orig) = original_mpp {
        if let Ok(base) = crate::mpp::read_mpp_bytes(orig.to_vec(), "base") {
            let _ = crate::mppbuild::build_mpp(crate::mppbuild::Template::Original(orig, &base), &p);
            let mut cur = base.clone();
            if let Some(t) = cur.tasks.iter_mut().find(|t| !t.summary) {
                t.duration += DAY_MIN;
                t.name.push('!');
            }
            cur.schedule();
            if crate::mppwrite::unsupported_changes(&base, &cur).is_empty() {
                let _ = crate::mppwrite::write_mpp_bytes(orig.to_vec(), &base, &cur);
            }
        }
    }

    // insights
    let fc = crate::forecast::run(&p, 30, crate::forecast::Spread::Some, |_| true);
    let _ = fc.percentile(80.0);
    let report = crate::report::Report::build(&p, Some((&p, "last week".into())), today, Some(&fc));
    let _ = report.text();
    let _ = report.pdf();
    let _ = crate::workload::compute(&p);
    let mut changed = p.clone();
    if let Some(t) = changed.tasks.iter_mut().find(|t| !t.summary) {
        t.duration += DAY_MIN;
        t.percent = 50;
    }
    changed.schedule();
    let plan = crate::diff::plan_merge(Some(&p), &p, &changed);
    let _ = plan.conflicts();
    let _ = crate::diff::apply_merge(&p, &plan);
    if p.tasks.len() <= 400 {
        let goal = crate::recovery::default_goal(&p).as_of(today);
        let r = crate::recovery::find(&p, &goal);
        let _ = crate::recovery::text(&r, &p);
    }
    let _ = crate::easy::parse_quick_add(&p, "Bake cake 2 days after Buy flour @Sam", today, None);
}

/// Each view drawn for a few frames, as after opening the plan.
fn draw_plan(ctx: &egui::Context, p: Project) {
    use crate::app::View;
    let mut app = crate::chart::test_app_in(ctx, p);
    app.sel = if app.proj.tasks.is_empty() { vec![] } else { vec![0] };
    let _ = app.issues();
    let mut frame = eframe::Frame::_new_kittest();
    let views = [View::Grid, View::Gantt, View::Tracking, View::TaskSheet, View::Board, View::Resources, View::Workload, View::Network, View::Calendar];
    let mut clock = 0.0;
    for v in views {
        app.view = v;
        for _ in 0..2 {
            clock += 0.016;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))),
                time: Some(clock),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut frame)).textures_delta.clear();
            // the app catches a bug in a frame and goes on; pass it on (the hook has already
            // noted where it happened, and resume_unwind doesn't call it again)
            if app.bug_at.is_some() {
                let text = match &app.dialog {
                    Some(crate::dialogs::Dialog::Message { text, .. }) => text.clone(),
                    _ => "a bug in a frame".into(),
                };
                std::panic::resume_unwind(Box::new(text));
            }
        }
    }
}

thread_local! {
    static WHERE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

struct Finding {
    stage: &'static str,
    kind: Kind,
    msg: String,
    input: Vec<u8>,
}

fn guarded(stage: &'static str, f: impl FnOnce()) -> Result<(), (&'static str, String)> {
    WHERE.with(|w| *w.borrow_mut() = None);
    catch_unwind(AssertUnwindSafe(f)).map_err(|e| {
        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        let at = WHERE.with(|w| w.borrow().clone()).unwrap_or_default();
        (stage, format!("{at}: {msg}"))
    })
}

struct Outcome {
    findings: Vec<Finding>,
    slow: Vec<(Kind, Duration, Vec<u8>)>,
    opened: usize,
}

fn fuzz(iters: usize, seed: u64, draw: bool) -> Outcome {
    // note where a panic on this thread happened (and say nothing: it's reported); panics
    // in other tests running meanwhile print as usual
    let prev: std::sync::Arc<dyn Fn(&std::panic::PanicHookInfo) + Send + Sync> = std::panic::take_hook().into();
    let me = std::thread::current().id();
    let others = prev.clone();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() != me {
            return others(info);
        }
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        WHERE.with(|w| *w.borrow_mut() = Some(loc));
    }));
    let seeds = seeds();
    let mut rng = Rng(seed);
    let ctx = egui::Context::default();
    let scratch = std::env::temp_dir().join(format!("plandeck-fuzz-current-{seed}"));
    let mut out = Outcome { findings: vec![], slow: vec![], opened: 0 };
    let mut seen = std::collections::HashSet::new();
    for n in 0..iters {
        let kind = KINDS[n % KINDS.len()];
        let pool: Vec<&Vec<u8>> = seeds.iter().filter(|(k, _)| *k == kind).map(|(_, d)| d).collect();
        let base = pool[rng.below(pool.len())];
        let other = &seeds[rng.below(seeds.len())].1;
        let data = match kind {
            Kind::Native if !rng.chance(4) => mutate_json(&mut rng, base).unwrap_or_else(|| base.clone()),
            Kind::Link if !rng.chance(4) => {
                let json = native_json_of_link(base).unwrap_or_default();
                to_link(&mutate_json(&mut rng, &json).unwrap_or(json))
            }
            _ => {
                let mut d = base.clone();
                mutate_bytes(&mut rng, &mut d, other);
                d
            }
        };
        let _ = std::fs::write(&scratch, &data);
        let t0 = Instant::now();
        let mut opened = None;
        let mut failed = guarded("open", || opened = open(kind, &data).ok());
        if let Some(p) = &opened {
            out.opened += 1;
            let orig = (kind == Kind::Mpp).then_some(&data[..]);
            if failed.is_ok() {
                failed = guarded("use", || use_plan(p, orig));
            }
            if failed.is_ok() && draw {
                failed = guarded("draw", || draw_plan(&ctx, p.clone()));
            }
        }
        let took = t0.elapsed();
        if let Err((stage, msg)) = failed {
            // one of each, by where it failed
            let key = format!("{stage} {}", msg.split(": ").next().unwrap_or(""));
            if seen.insert(key) {
                out.findings.push(Finding { stage, kind, msg, input: data });
            }
        } else if took > Duration::from_secs(3) {
            out.slow.push((kind, took, data));
        }
    }
    std::panic::set_hook(Box::new(move |info| prev(info)));
    let _ = std::fs::remove_file(&scratch);
    out
}

fn report(o: &Outcome, iters: usize) -> String {
    let dir = std::env::temp_dir().join("plandeck-fuzz-findings");
    let tag = std::process::id();
    let _ = std::fs::create_dir_all(&dir);
    let mut s = format!("{iters} inputs, {} opened\n", o.opened);
    for (i, f) in o.findings.iter().enumerate() {
        let file = dir.join(format!("panic-{tag}-{i}-{:?}", f.kind).to_lowercase());
        let _ = std::fs::write(&file, &f.input);
        s += &format!("PANIC in {} ({:?}): {}\n    input: {}\n", f.stage, f.kind, f.msg, file.display());
    }
    for (i, (k, t, d)) in o.slow.iter().enumerate() {
        let file = dir.join(format!("slow-{tag}-{i}-{k:?}").to_lowercase());
        let _ = std::fs::write(&file, d);
        s += &format!("SLOW ({k:?}) {:.1}s\n    input: {}\n", t.as_secs_f64(), file.display());
    }
    s
}

fn env<T: std::str::FromStr>(k: &str, d: T) -> T {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

/// A few inputs of each kind on every `cargo test` (a debug build, where an overflow panics
/// too). Not drawn, and not timed: debug builds are slow.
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

/// One saved input, with what each step took:
/// `FUZZ_FILE=… FUZZ_KIND=csv [FUZZ_STEP=rescue] cargo test --release fuzz::one -- --ignored --nocapture`
#[test]
#[ignore]
fn one() {
    let path = std::env::var("FUZZ_FILE").expect("FUZZ_FILE");
    let kind = match std::env::var("FUZZ_KIND").unwrap_or_default().as_str() {
        "mpp" => Kind::Mpp,
        "mpx" => Kind::Mpx,
        "xml" => Kind::Xml,
        "csv" => Kind::Csv,
        "link" => Kind::Link,
        _ => Kind::Native,
    };
    let data = std::fs::read(path).unwrap();
    let t = Instant::now();
    let p = open(kind, &data);
    let data = &data;
    println!("open {:?}: {:?}", t.elapsed(), p.as_ref().map(|p| (p.tasks.len(), p.resources.len(), p.calendars.len())).map_err(|e| e.clone()));
    let Ok(p) = p else { return };
    type Step<'a> = (&'a str, Box<dyn Fn(&Project) + 'a>);
    let steps: Vec<Step> = vec![
        ("schedule", Box::new(|p: &Project| p.clone().schedule())),
        ("xml", Box::new(|p: &Project| drop(crate::xmlio::read_mspdi(&crate::xmlio::write_mspdi(p), "b")))),
        ("mpx", Box::new(|p: &Project| drop(crate::mpx::write_mpx_bytes(p).map(|b| crate::mpx::read_mpx_bytes(&b, "b"))))),
        ("csv", Box::new(|p: &Project| drop(crate::csv::read_csv(&crate::xmlio::write_csv(p), "b")))),
        ("mpp", Box::new(|p: &Project| drop(crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, p)))),
        ("forecast", Box::new(|p: &Project| drop(crate::forecast::run(p, 30, crate::forecast::Spread::Some, |_| true)))),
        ("report", Box::new(|p: &Project| drop(crate::report::Report::build(p, None, NaiveDate::from_ymd_opt(2026, 4, 15).unwrap(), None).pdf()))),
        ("workload", Box::new(|p: &Project| drop(crate::workload::compute(p)))),
        ("rescue", Box::new(|p: &Project| drop(crate::recovery::find(p, &crate::recovery::default_goal(p))))),
        ("everything", Box::new(|p: &Project| use_plan(p, None))),
        ("mpp-original", Box::new(move |p: &Project| drop(crate::mppbuild::build_mpp(crate::mppbuild::Template::Original(data, p), p)))),
        ("mpp-in-place", Box::new(move |p: &Project| {
            let mut cur = p.clone();
            if let Some(t) = cur.tasks.iter_mut().find(|t| !t.summary) {
                t.duration += DAY_MIN;
                t.name.push('!');
            }
            cur.schedule();
            drop(crate::mppwrite::write_mpp_bytes(data.clone(), p, &cur))
        })),
        ("draw", Box::new(|p: &Project| draw_plan(&egui::Context::default(), p.clone()))),
    ];
    let only = std::env::var("FUZZ_STEP").ok();
    for (name, f) in steps {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        let t = Instant::now();
        f(&p);
        println!("{name} {:?}", t.elapsed());
    }
}

/// What the slow insights cost on a large, ordinary plan.
#[test]
#[ignore]
fn insights_on_a_big_plan() {
    let sizes: Vec<usize> = std::env::var("PHASES").ok().map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![10, 50, 200]);
    for phases in sizes {
        let mut p = crate::perf::big_plan(phases);
        p.schedule();
        let t = Instant::now();
        let fc = crate::forecast::run(&p, crate::forecast::RUNS, crate::forecast::Spread::Some, |_| true);
        let tf = t.elapsed();
        // a deadline it misses, so there's something to rescue
        let finish = p.finish_date();
        let goal = crate::recovery::Goal::project_by(&p, finish.date() - chrono::Duration::days(10));
        let t = Instant::now();
        let mut r = crate::recovery::find(&p, &goal);
        let tr = t.elapsed();
        let t = Instant::now();
        crate::recovery::add_odds(&p, &mut r, crate::recovery::ODDS_RUNS, |_| {});
        println!("{} tasks: forecast {tf:?} (p80 {}), rescue find {tr:?} ({} tries, {} options), odds {:?}", p.tasks.len(), fc.percentile(80.0), r.tried, r.fixes.len(), t.elapsed());
    }
}
