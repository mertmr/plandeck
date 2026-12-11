//! Auto-updater (GitHub Releases) and browser stub.

use std::path::Path;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "https://github.com/mertmr/plandeck";
pub const RELEASES_PAGE: &str = "https://github.com/mertmr/plandeck/releases/latest";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub page: String,
    #[cfg(not(target_arch = "wasm32"))]
    asset: Option<(String, String)>,
    #[cfg(not(target_arch = "wasm32"))]
    sums: Option<String>,
    pub can_install: bool,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Clone, Debug, Default)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    Available(Release),
    Downloading { version: String, got: u64, total: u64 },
    Installed(Release),
    Failed { msg: String, release: Option<Release> },
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    const ON_THE_WEB: &str = "This is PlanDeck on the web, which is always the newest version.";

    #[derive(Clone)]
    pub struct Updater { notice: Rc<RefCell<Option<String>>> }

    impl Updater {
        pub fn inert(_: &egui::Context) -> Self { Self { notice: Default::default() } }
        pub fn start(ctx: &egui::Context, _: bool, _: String) -> Self { Self::inert(ctx) }
        pub fn phase(&self) -> Phase { Phase::Idle }
        pub fn take_notice(&self) -> Option<String> { self.notice.borrow_mut().take() }
        pub fn offered(&self) -> Option<Release> { None }
        pub fn set_config(&self, _: bool, _: &str) {}
        pub fn dismiss(&self) {}
        pub fn check_now(&self) { *self.notice.borrow_mut() = Some(ON_THE_WEB.into()); }
        pub fn install(&self, _: Release) {}
    }

    pub fn managed_by() -> Option<&'static str> { Some(ON_THE_WEB) }
    pub fn relaunch(_: Option<&Path>) -> Result<(), String> { Err("Reload the page to restart PlanDeck.".into()) }
    pub fn open_page(url: &str) { crate::storage::open_page(url); }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::*;
    use crate::sysproxy::Route;
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const FEED: &str = "https://api.github.com/repos/mertmr/plandeck/releases/latest";
    const FIRST_CHECK: Duration = Duration::from_secs(4);
    const RECHECK: Duration = Duration::from_secs(6 * 3600);
    const MAX_DOWNLOAD: u64 = 300 * 1024 * 1024;
    const SUMS_FILE: &str = "SHA256SUMS.txt";
    const ASSET_SUFFIX: Option<&str> = if cfg!(target_os = "macos") {
        Some("-macos-universal.zip")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("-windows-x64.exe")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("-linux-x64.tar.gz")
    } else {
        None
    };

    #[derive(Default)]
    struct Shared {
        phase: Phase,
        auto_install: bool,
        skip: String,
        busy: bool,
        manual: bool,
        notice: Option<String>,
        installed: Option<Release>,
    }

    #[derive(Clone)]
    pub struct Updater { shared: Arc<Mutex<Shared>>, ctx: egui::Context }

    impl Updater {
        pub fn inert(ctx: &egui::Context) -> Self { Self { shared: Default::default(), ctx: ctx.clone() } }

        pub fn start(ctx: &egui::Context, auto_install: bool, skip: String) -> Self {
            cleanup();
            let u = Self { shared: Arc::new(Mutex::new(Shared { auto_install, skip, ..Default::default() })), ctx: ctx.clone() };
            if blocked().is_none() {
                u.spawn("update-check", |bg| {
                    std::thread::sleep(FIRST_CHECK);
                    loop {
                        bg.run_check(false);
                        std::thread::sleep(RECHECK);
                    }
                });
            }
            u
        }

        pub fn phase(&self) -> Phase { self.lock().phase.clone() }
        pub fn take_notice(&self) -> Option<String> { self.lock().notice.take() }

        pub fn offered(&self) -> Option<Release> {
            match self.phase() {
                Phase::Available(r) | Phase::Installed(r) => Some(r),
                Phase::Failed { release, .. } => release,
                _ => None,
            }
        }

        pub fn set_config(&self, auto_install: bool, skip: &str) {
            let mut s = self.lock();
            s.auto_install = auto_install;
            if s.skip != skip { s.skip = skip.to_string(); }
        }

        pub fn dismiss(&self) {
            let mut s = self.lock();
            if !matches!(s.phase, Phase::Checking | Phase::Downloading { .. }) { s.phase = Phase::Idle; }
        }

        pub fn check_now(&self) {
            if let Some(m) = blocked() { return self.notice(m.into()); }
            self.spawn("update-check", |me| me.run_check(true));
        }

        pub fn install(&self, r: Release) {
            self.spawn("update-install", move |me| {
                if me.begin_busy(true, false).is_some() {
                    me.download_and_install(r);
                    me.lock().busy = false;
                }
            });
        }

        fn spawn(&self, name: &str, f: impl FnOnce(Self) + Send + 'static) {
            let me = self.clone();
            let _ = std::thread::Builder::new().name(name.into()).spawn(move || f(me));
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, Shared> { self.shared.lock().unwrap_or_else(|e| e.into_inner()) }
        fn set(&self, phase: Phase) { self.lock().phase = phase; self.ctx.request_repaint(); }
        fn notice(&self, msg: String) { self.lock().notice = Some(msg); self.ctx.request_repaint(); }

        fn begin_busy(&self, manual: bool, skip_if_installed: bool) -> Option<(bool, String)> {
            let mut s = self.lock();
            if s.busy || (skip_if_installed && !manual && s.installed.is_some()) { return None; }
            s.busy = true;
            s.manual = manual;
            Some((s.auto_install, s.skip.clone()))
        }

        fn run_check(&self, manual: bool) {
            let Some((auto_install, skip)) = self.begin_busy(manual, true) else { return };
            if manual { self.set(Phase::Checking); }
            match latest() {
                Err(e) if manual => { self.set(Phase::Idle); self.notice(format!("Couldn't check for updates: {e}")); }
                Ok(r) if !is_newer(&r.version, CURRENT) => if manual {
                    self.set(Phase::Idle);
                    self.notice(format!("PlanDeck {CURRENT} is the latest version."));
                },
                Err(_) => {}
                Ok(r) if !manual && r.version == skip => {}
                Ok(mut r) => {
                    if let Some(done) = self.lock().installed.clone().filter(|d| d.version == r.version) {
                        self.set(Phase::Installed(done));
                    } else {
                        r.can_install = r.asset.is_some() && install_target().is_ok();
                        if auto_install && r.can_install { self.download_and_install(r); } else { self.set(Phase::Available(r)); }
                    }
                }
            }
            self.lock().busy = false;
        }

        fn download_and_install(&self, r: Release) {
            let manual = self.lock().manual;
            let version = r.version.clone();
            self.set(Phase::Downloading { version: version.clone(), got: 0, total: 0 });
            match fetch_and_place(&r, |got, total| self.set(Phase::Downloading { version: version.clone(), got, total })) {
                Ok(()) => { self.lock().installed = Some(r.clone()); self.set(Phase::Installed(r)); }
                Err(e) if !manual => { eprintln!("update: {e}"); self.set(Phase::Available(r)); }
                Err(e) => self.set(Phase::Failed { msg: e, release: Some(r) }),
            }
        }
    }

    fn fetch_and_place(r: &Release, progress: impl FnMut(u64, u64)) -> Result<(), String> {
        let (url, name) = r.asset.clone().ok_or("This release has no download for this system.")?;
        let target = install_target()?;
        let sums_url = r.sums.clone().ok_or("The release has no SHA256SUMS.txt to check the download against.")?;
        let sums = String::from_utf8(get_bytes(&sums_url, 1 << 20, |_, _| {})?).map_err(|_| "SHA256SUMS.txt isn't text")?;
        let want = expected_sha256(&sums, &name).ok_or_else(|| format!("SHA256SUMS.txt has no entry for {name}"))?;
        let bytes = get_bytes(&url, MAX_DOWNLOAD, progress)?;
        if !hex_sha256(&bytes).eq_ignore_ascii_case(&want) {
            return Err(format!("The download of {name} is damaged (its SHA-256 doesn't match the release). Nothing was changed."));
        }
        let work = new_work_dir(&std::env::temp_dir()).map_err(|e| format!("Couldn't make a folder for the download: {e}"))?;
        let file = work.join(Path::new(&name).file_name().ok_or("The download has no file name.")?);
        let res = write_new(&file, &bytes).map_err(|e| format!("Couldn't save the download: {e}")).and_then(|_| place(&target, &file, &work, &r.version));
        let _ = std::fs::remove_dir_all(&work);
        res
    }

    fn new_work_dir(parent: &Path) -> std::io::Result<PathBuf> {
        use std::hash::BuildHasher;
        let mut last = None;
        for _ in 0..16 {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
            let id = std::collections::hash_map::RandomState::new().hash_one((nanos, std::process::id()));
            let dir = parent.join(format!("plandeck-update-{id:016x}"));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            match b.create(&dir) {
                Ok(()) => return Ok(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or_else(|| std::io::Error::other("no free name")))
    }

    fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        f.write_all(bytes)?;
        f.sync_all()
    }

    pub fn self_update_cli() -> Result<String, String> {
        if let Some(m) = blocked() { return Err(m.into()); }
        cleanup();
        let r = latest().map_err(|e| format!("couldn't check for updates: {e}"))?;
        if !is_newer(&r.version, CURRENT) { return Ok(format!("PlanDeck {CURRENT} is the latest version.")); }
        install_target()?;
        eprintln!("Installing PlanDeck {} (this is {CURRENT})", r.version);
        fetch_and_place(&r, |_, _| {})?;
        Ok(format!("PlanDeck {} is installed; it runs the next time PlanDeck starts.", r.version))
    }

    fn blocked() -> Option<&'static str> {
        managed_by().or_else(|| {
            std::env::var_os("PLANDECK_NO_UPDATES").is_some_and(|v| !v.is_empty() && v != "0")
                .then_some("Updates are turned off on this computer (PLANDECK_NO_UPDATES).")
        })
    }

    pub fn managed_by() -> Option<&'static str> {
        if from_store() {
            Some("PlanDeck was installed from the Microsoft Store, which keeps it up to date.")
        } else if cfg!(target_os = "windows") && std::env::current_exe().ok().and_then(|e| e.parent().map(scoop_dir)).unwrap_or(false) {
            Some("PlanDeck was installed with Scoop; run \"scoop update plandeck\" to update it.")
        } else {
            None
        }
    }

    fn from_store() -> bool {
        #[cfg(target_os = "windows")]
        {
            #[link(name = "kernel32")]
            extern "system" { fn GetCurrentPackageFullName(len: *mut u32, name: *mut u16) -> i32; }
            let mut len = 0u32;
            // SAFETY: with a zero length the call only reports the size the name needs.
            return unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) } != 15700;
        }
        #[cfg(not(target_os = "windows"))]
        false
    }

    fn scoop_dir(dir: &Path) -> bool {
        dir.parent().and_then(Path::parent).and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case("apps"))
            && dir.join("manifest.json").is_file() && dir.join("install.json").is_file()
    }

    fn agent(roots: ureq::tls::RootCerts, route: Option<&Route>) -> ureq::Agent {
        use ureq::tls::{TlsConfig, TlsProvider};
        let provider = if cfg!(any(target_os = "windows", target_os = "macos")) { TlsProvider::NativeTls } else { TlsProvider::Rustls };
        let cfg = ureq::Agent::config_builder()
            .tls_config(TlsConfig::builder().provider(provider).root_certs(roots).build())
            .user_agent(format!("PlanDeck/{CURRENT}"))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(15 * 60)))
            .max_redirects(0);
        match route {
            None => cfg,
            Some(Route::Direct) => cfg.proxy(None),
            Some(Route::Proxy(p)) => cfg.proxy(ureq::Proxy::new(p).ok()),
        }.build().into()
    }

    fn net_err(e: ureq::Error) -> String {
        match e {
            ureq::Error::StatusCode(403 | 429) => "GitHub is limiting requests; try again in a while.".into(),
            ureq::Error::StatusCode(404) => "no release found.".into(),
            ureq::Error::StatusCode(c) => format!("the server answered {c}."),
            ureq::Error::HostNotFound => "no internet connection.".into(),
            e => format!("{e}."),
        }
    }

    fn get_once(url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
        use ureq::tls::RootCerts;
        let routes: Vec<Option<Route>> = if ureq::Proxy::try_from_env().is_some() {
            vec![None]
        } else {
            crate::sysproxy::routes(url).into_iter().map(Some).collect()
        };
        let mut last = None;
        for route in routes {
            let res = match agent(RootCerts::PlatformVerifier, route.as_ref()).get(url).header("Accept", accept).call() {
                #[cfg(not(any(target_os = "windows", target_os = "macos")))]
                Err(ureq::Error::Rustls(_)) => agent(RootCerts::WebPki, route.as_ref()).get(url).header("Accept", accept).call(),
                r => r,
            };
            match res {
                Err(e) if matches!(e, ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::ConnectProxyFailed(_)) => last = Some(e),
                r => return r.map_err(net_err),
            }
        }
        Err(last.map_or_else(|| "no way to reach the server.".into(), net_err))
    }

    fn get(url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
        let mut url = url.to_string();
        for _ in 0..10 {
            let resp = get_once(&url, accept)?;
            let loc = matches!(resp.status().as_u16(), 301 | 302 | 303 | 307 | 308)
                .then(|| resp.headers().get("location").and_then(|v| v.to_str().ok())).flatten();
            let Some(loc) = loc else { return Ok(resp) };
            url = redirect_target(&url, loc).ok_or("the server sent a download to an address that can't be used.")?;
        }
        Err("the server redirected too many times.".into())
    }

    fn redirect_target(from: &str, location: &str) -> Option<String> {
        let (scheme, rest) = from.split_once("://")?;
        let origin_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let origin = &from[..scheme.len() + 3 + origin_end];
        let next = if location.contains("://") {
            location.to_string()
        } else if let Some(r) = location.strip_prefix("//") {
            format!("{scheme}://{r}")
        } else if location.starts_with('/') {
            format!("{origin}{location}")
        } else {
            let path = rest[origin_end..].split(['?', '#']).next().unwrap_or("");
            let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
            format!("{origin}{dir}{location}")
        };
        let to = next.split_once("://")?.0.to_ascii_lowercase();
        (to == "https" || (to == "http" && !scheme.eq_ignore_ascii_case("https"))).then_some(next)
    }

    fn get_bytes(url: &str, limit: u64, mut progress: impl FnMut(u64, u64)) -> Result<Vec<u8>, String> {
        let mut resp = get(url, "application/octet-stream")?;
        let total = resp.body().content_length().unwrap_or(0);
        if total > limit { return Err("The download is larger than expected.".into()); }
        let mut out = Vec::with_capacity(total as usize);
        let mut reader = resp.body_mut().with_config().limit(limit).reader();
        let mut buf = vec![0u8; 64 * 1024];
        let mut last = std::time::Instant::now();
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("The download stopped: {e}"))?;
            if n == 0 { break; }
            out.extend_from_slice(&buf[..n]);
            if last.elapsed() > Duration::from_millis(100) {
                progress(out.len() as u64, total);
                last = std::time::Instant::now();
            }
        }
        progress(out.len() as u64, total);
        Ok(out)
    }

    fn latest() -> Result<Release, String> {
        let feed = std::env::var("PLANDECK_UPDATE_FEED").unwrap_or_else(|_| FEED.to_string());
        let from_api = (|| {
            let mut resp = get(&feed, "application/vnd.github+json")?;
            let text = resp.body_mut().read_to_string().map_err(|e| format!("{e}."))?;
            parse_release(&text, ASSET_SUFFIX)
        })();
        match from_api {
            Err(e) if feed == FEED => {
                let resp = get_once(RELEASES_PAGE, "text/html").map_err(|_| e.clone())?;
                let page = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or(e.clone())?;
                release_at(page, ASSET_SUFFIX).map_err(|_| e)
            }
            r => r,
        }
    }

    fn version_of_tag(tag: &str) -> Result<String, String> {
        let version = tag.trim_start_matches(['v', 'V']).to_string();
        parse_version(&version).ok_or_else(|| format!("'{tag}' isn't a version number."))?;
        Ok(version)
    }

    fn release_at(page: &str, suffix: Option<&str>) -> Result<Release, String> {
        let tag = page.rsplit_once("/releases/tag/").map(|(_, t)| t).filter(|t| !t.is_empty() && !t.contains('/')).ok_or("no release found.")?;
        let version = version_of_tag(tag)?;
        let dl = format!("{REPO}/releases/download/{tag}");
        let asset = suffix.map(|suf| { let n = format!("PlanDeck-v{version}{suf}"); (format!("{dl}/{n}"), n) });
        Ok(Release { version, page: page.to_string(), asset, sums: Some(format!("{dl}/{SUMS_FILE}")), can_install: false })
    }

    fn parse_release(json: &str, suffix: Option<&str>) -> Result<Release, String> {
        #[derive(serde::Deserialize)]
        struct GhAsset { name: String, browser_download_url: String }
        #[derive(serde::Deserialize)]
        struct GhRelease { tag_name: Option<String>, html_url: Option<String>, #[serde(default)] assets: Vec<GhAsset> }
        let g: GhRelease = serde_json::from_str(json).map_err(|_| "the release information couldn't be read.")?;
        let version = version_of_tag(g.tag_name.as_deref().ok_or("the release has no version.")?)?;
        let asset = suffix.and_then(|suf| g.assets.iter().find(|a| a.name.starts_with("PlanDeck-") && a.name.ends_with(suf)).map(|a| (a.browser_download_url.clone(), a.name.clone())));
        let sums = g.assets.iter().find(|a| a.name == SUMS_FILE).map(|a| a.browser_download_url.clone());
        Ok(Release { version, page: g.html_url.unwrap_or_else(|| RELEASES_PAGE.into()), asset, sums, can_install: false })
    }

    fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
        let mut it = s.split(['-', '+']).next()?.split('.').map(str::parse::<u64>);
        let v = (it.next()?.ok()?, it.next().unwrap_or(Ok(0)).ok()?, it.next().unwrap_or(Ok(0)).ok()?);
        it.next().is_none().then_some(v)
    }

    fn is_newer(a: &str, b: &str) -> bool { parse_version(a).zip(parse_version(b)).is_some_and(|(a, b)| a > b) }

    fn expected_sha256(sums: &str, name: &str) -> Option<String> {
        sums.lines().find_map(|l| {
            let mut it = l.split_whitespace();
            let (hash, file) = (it.next()?, it.next()?.trim_start_matches('*'));
            (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_string())
        })
    }

    fn hex_sha256(bytes: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn install_target() -> Result<PathBuf, String> {
        if let Some(m) = managed_by() { return Err(m.into()); }
        if cfg!(debug_assertions) { return Err("This is a development build; it isn't updated automatically.".into()); }
        let exe = std::env::current_exe().map_err(|e| format!("Couldn't find PlanDeck's own file: {e}"))?;
        let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
        let s = exe.to_string_lossy().replace('\\', "/");
        if ["/target/release/", "/target/debug/", "/target/x86_64", "/target/aarch64"].iter().any(|p| s.contains(p)) {
            return Err("This copy was built from source; it isn't updated automatically.".into());
        }
        let target = if cfg!(target_os = "macos") {
            let app = exe.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app")).ok_or("PlanDeck isn't running from PlanDeck.app.")?;
            if s.contains("/AppTranslocation/") { return Err("Move PlanDeck to the Applications folder first, then it can update itself.".into()); }
            app.to_path_buf()
        } else { exe };
        let dir = target.parent().ok_or("PlanDeck's folder couldn't be found.")?;
        let probe = dir.join(format!(".plandeck-write-test-{}", std::process::id()));
        let ok = std::fs::File::create(&probe).and_then(|mut f| f.write_all(b"x")).is_ok();
        let _ = std::fs::remove_file(&probe);
        if !ok { return Err(format!("PlanDeck can't write to {}, so it can't replace itself there.", dir.display())); }
        Ok(target)
    }

    fn cleanup() {
        if let Ok(exe) = std::env::current_exe() {
            if cfg!(target_os = "windows") { let _ = std::fs::remove_file(old_name(&exe)); }
            if let Some(dir) = exe.parent() { let _ = std::fs::remove_file(dir.join(".plandeck.new")); }
        }
    }

    fn old_name(exe: &Path) -> PathBuf {
        let mut s = exe.as_os_str().to_owned();
        s.push(".old");
        PathBuf::from(s)
    }

    #[cfg(unix)]
    fn run(cmd: &str, args: &[&str], paths: &[&Path]) -> Result<String, String> {
        let out = std::process::Command::new(cmd).args(args).args(paths).output().map_err(|e| format!("Couldn't run {cmd}: {e}"))?;
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        if out.status.success() { Ok(text) } else { Err(format!("{cmd} failed: {}", text.trim())) }
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn swap_path(target: &Path, new: &Path, old: &Path, is_dir: bool) -> Result<(), String> {
        let _ = if is_dir { std::fs::remove_dir_all(old) } else { std::fs::remove_file(old) };
        std::fs::rename(target, old).map_err(|e| format!("Couldn't move the old version aside: {e}"))?;
        if let Err(e) = std::fs::rename(new, target) {
            let _ = std::fs::rename(old, target);
            return Err(format!("Couldn't put the new version in place: {e}"));
        }
        if is_dir { let _ = std::fs::remove_dir_all(old); }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn place(target: &Path, download: &Path, _work: &Path, version: &str) -> Result<(), String> {
        let stage = target.parent().ok_or("no folder")?.join(format!(".PlanDeck-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&stage);
        let res = (|| {
            run("ditto", &["-x", "-k"], &[download, &stage])?;
            let new_app = stage.join("PlanDeck.app");
            if !new_app.join("Contents/MacOS/plandeck").exists() { return Err("The download doesn't contain PlanDeck.app.".into()); }
            run("codesign", &["--verify", "--deep", "--strict"], &[&new_app]).map_err(|_| "The downloaded app's signature isn't valid. Nothing was changed.")?;
            let team = |p: &Path| run("codesign", &["-dv", "--verbose=2"], &[p]).ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("TeamIdentifier=").map(|x| x.trim().to_string()))).filter(|t| t != "not set");
            if let Some(mine) = team(target) {
                if team(&new_app).as_deref() != Some(mine.as_str()) { return Err("The downloaded app isn't signed by PlanDeck's developer. Nothing was changed.".into()); }
            }
            let plist = new_app.join("Contents/Info.plist");
            let v = run("plutil", &["-extract", "CFBundleShortVersionString", "raw"], &[&plist]).unwrap_or_default();
            if v.trim() != version { return Err(format!("The download is version {} instead of {version}. Nothing was changed.", v.trim())); }
            swap_path(target, &new_app, &target.with_file_name(format!(".PlanDeck-old-{}.app", std::process::id())), true)
        })();
        let _ = std::fs::remove_dir_all(&stage);
        res
    }

    #[cfg(target_os = "windows")]
    fn place(target: &Path, download: &Path, _work: &Path, _version: &str) -> Result<(), String> {
        let new = target.with_file_name(".plandeck.new");
        std::fs::copy(download, &new).map_err(|e| format!("Couldn't copy the new version: {e}"))?;
        let res = swap_path(target, &new, &old_name(target), false);
        if res.is_err() { let _ = std::fs::remove_file(&new); }
        res
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn place(target: &Path, download: &Path, work: &Path, _version: &str) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let out = work.join("unpacked");
        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let status = std::process::Command::new("tar").arg("-xzf").arg(download).arg("-C").arg(&out).output().map_err(|e| format!("Couldn't run tar: {e}"))?;
        if !status.status.success() { return Err(format!("tar failed: {}", String::from_utf8_lossy(&status.stderr).trim())); }
        let bin = out.join("PlanDeck").join("plandeck");
        if !bin.is_file() { return Err("The download doesn't contain the plandeck program.".into()); }
        let new = target.with_file_name(".plandeck.new");
        std::fs::copy(&bin, &new).map_err(|e| format!("Couldn't copy the new version: {e}"))?;
        let _ = std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755));
        std::fs::rename(&new, target).map_err(|e| { let _ = std::fs::remove_file(&new); format!("Couldn't put the new version in place: {e}") })
    }

    #[cfg(not(any(unix, target_os = "windows")))]
    fn place(_: &Path, _: &Path, _: &Path, _: &str) -> Result<(), String> { Err("Updates aren't supported on this system.".into()) }

    pub fn relaunch(file: Option<&Path>) -> Result<(), String> {
        let target = install_target()?;
        let mut cmd = if cfg!(target_os = "macos") {
            let mut c = std::process::Command::new("/bin/sh");
            c.args(["-c", r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; shift; exec /usr/bin/open "$@""#, "sh"]).arg(std::process::id().to_string());
            if let Some(f) = file { c.arg("-a").arg(&target).arg(f); } else { c.arg(&target); }
            c
        } else {
            let mut c = std::process::Command::new(&target);
            if let Some(f) = file { c.arg(f); }
            c
        };
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        cmd.spawn().map(|_| ()).map_err(|e| format!("Couldn't start the new version: {e}"))
    }

    pub fn open_page(url: &str) {
        let _ = if cfg!(target_os = "macos") {
            std::process::Command::new("open").arg(url).spawn()
        } else if cfg!(target_os = "windows") {
            std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn()
        } else {
            std::process::Command::new("xdg-open").arg(url).spawn()
        };
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn release_from_page_redirect() {
            let r = release_at("https://github.com/mertmr/plandeck/releases/tag/v0.7.3", Some("-macos-universal.zip")).unwrap();
            let d = "https://github.com/mertmr/plandeck/releases/download/v0.7.3";
            assert_eq!(r.version, "0.7.3");
            assert_eq!(r.asset, Some((format!("{d}/PlanDeck-v0.7.3-macos-universal.zip"), "PlanDeck-v0.7.3-macos-universal.zip".into())));
            assert_eq!(r.sums.as_deref(), Some(&*format!("{d}/SHA256SUMS.txt")));
            assert!(release_at("https://github.com/mertmr/plandeck/releases", None).is_err());
            assert!(release_at("https://github.com/mertmr/plandeck/releases/tag/nightly", None).is_err());
        }

        #[test]
        fn redirects_resolve_and_never_drop_https() {
            let from = "https://github.com/o/r/releases/download/v1/a.zip?x=1";
            let cdn = "https://release-assets.githubusercontent.com/x?sig=1";
            for (src, loc, want) in [
                (from, cdn, Some(cdn)),
                (from, "/o/r/b.zip", Some("https://github.com/o/r/b.zip")),
                (from, "b.zip", Some("https://github.com/o/r/releases/download/v1/b.zip")),
                (from, "//cdn.example/f", Some("https://cdn.example/f")),
                (from, "http://cdn.example/f", None),
                ("http://127.0.0.1:8765/feed", "http://127.0.0.1:8765/f", Some("http://127.0.0.1:8765/f")),
                (from, "ftp://cdn.example/f", None),
            ] {
                assert_eq!(redirect_target(src, loc).as_deref(), want);
            }
        }

        #[test]
        fn download_folder_is_new_private_and_not_reused() {
            let parent = std::env::temp_dir().join(format!("plandeck-update-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&parent);
            std::fs::create_dir_all(&parent).unwrap();
            let (a, b) = (new_work_dir(&parent).unwrap(), new_work_dir(&parent).unwrap());
            assert_ne!(a, b);
            #[cfg(unix)]
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&a).unwrap().permissions()) & 0o077, 0);
            let f = a.join("x.tar.gz");
            write_new(&f, b"one").unwrap();
            assert!(write_new(&f, b"two").is_err());
            assert_eq!(std::fs::read(&f).unwrap(), b"one");
            #[cfg(unix)]
            {
                let (target, link) = (parent.join("victim"), b.join("y.tar.gz"));
                std::fs::write(&target, b"keep").unwrap();
                std::os::unix::fs::symlink(&target, &link).unwrap();
                assert!(write_new(&link, b"evil").is_err());
                assert_eq!(std::fs::read(&target).unwrap(), b"keep");
            }
            let _ = std::fs::remove_dir_all(&parent);
        }
    }
}

pub use imp::*;
