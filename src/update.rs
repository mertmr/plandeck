//! Updates: finds a newer PlanDeck on the project's GitHub releases page, downloads the build for
//! this system, checks it against the release's SHA256SUMS.txt and puts it in place of the
//! running copy. The new version starts the next time PlanDeck opens (or right away, with
//! "Restart now").
//!
//! Where the running copy can't be replaced (a development build, a read-only folder, an app run
//! straight from the disk image), PlanDeck only says that a new version exists and links to it.
//!
//! Environment: PLANDECK_NO_UPDATES=1 turns update checks off (for managed computers).
//! PLANDECK_UPDATE_FEED replaces the GitHub API address of the latest release (for testing).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The version of this build.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const FEED: &str = "https://api.github.com/repos/mertmr/plandeck/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/mertmr/plandeck/releases/latest";
/// Wait this long after start-up before the first check, then check again every few hours.
const FIRST_CHECK: Duration = Duration::from_secs(4);
const RECHECK: Duration = Duration::from_secs(6 * 3600);
/// Largest download accepted.
const MAX_DOWNLOAD: u64 = 300 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Release {
    /// For example "0.1.4".
    pub version: String,
    /// The release's web page.
    pub page: String,
    /// The download for this system and its SHA-256, if the release has one.
    asset: Option<(String, String)>,
    sums: Option<String>,
    /// This copy can replace itself with the release's download.
    pub can_install: bool,
}

#[derive(Clone, Debug, Default)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    /// A newer version that isn't installed: automatic installing is off, this copy can't be
    /// replaced, or the release has no build for this system.
    Available(Release),
    Downloading { version: String, got: u64, total: u64 },
    /// The new version is in place; it runs after a restart.
    Installed(Release),
    Failed { msg: String, release: Option<Release> },
}

/// What the background checks need from the settings.
#[derive(Clone, Default)]
struct Config {
    auto_install: bool,
    skip: String,
}

#[derive(Default)]
struct Shared {
    phase: Phase,
    config: Config,
    busy: bool,
    /// The last check was asked for by the person, so its outcome is reported even if nothing is new.
    manual: bool,
    /// Messages for the status bar ("PlanDeck is up to date").
    notice: Option<String>,
    /// The version put in place during this session (it runs after a restart).
    installed: Option<Release>,
}

#[derive(Clone)]
pub struct Updater {
    shared: Arc<Mutex<Shared>>,
    ctx: egui::Context,
}

impl Updater {
    /// An updater that only checks when asked.
    pub fn inert(ctx: &egui::Context) -> Updater {
        Updater { shared: Default::default(), ctx: ctx.clone() }
    }

    /// Starts the background checks (unless turned off).
    pub fn start(ctx: &egui::Context, auto_install: bool, skip: String) -> Updater {
        cleanup();
        let u = Updater { shared: Arc::new(Mutex::new(Shared { config: Config { auto_install, skip }, ..Default::default() })), ctx: ctx.clone() };
        if !disabled_by_env() && managed_by().is_none() {
            let bg = u.clone();
            let _ = std::thread::Builder::new().name("update-check".into()).spawn(move || {
                std::thread::sleep(FIRST_CHECK);
                loop {
                    bg.run_check(false);
                    std::thread::sleep(RECHECK);
                }
            });
        }
        u
    }

    pub fn phase(&self) -> Phase {
        self.lock().phase.clone()
    }

    /// Takes the latest message for the status bar.
    pub fn take_notice(&self) -> Option<String> {
        self.lock().notice.take()
    }

    /// The release currently offered or installed, if any.
    pub fn offered(&self) -> Option<Release> {
        match self.phase() {
            Phase::Available(r) | Phase::Installed(r) => Some(r),
            Phase::Failed { release, .. } => release,
            _ => None,
        }
    }

    /// Keeps the background checks in step with the settings.
    pub fn set_config(&self, auto_install: bool, skip: &str) {
        let mut s = self.lock();
        if s.config.auto_install != auto_install || s.config.skip != skip {
            s.config = Config { auto_install, skip: skip.to_string() };
        }
    }

    /// Hides the current offer (it comes back with the next check).
    pub fn dismiss(&self) {
        let mut s = self.lock();
        if !matches!(s.phase, Phase::Checking | Phase::Downloading { .. }) {
            s.phase = Phase::Idle;
        }
    }

    /// "Check for updates": checks now and reports the outcome, even when nothing is new.
    pub fn check_now(&self) {
        if let Some(m) = managed_by() {
            self.notice(m.into());
            return;
        }
        if disabled_by_env() {
            self.lock().notice = Some("Updates are turned off on this computer (PLANDECK_NO_UPDATES).".into());
            return;
        }
        let me = self.clone();
        let _ = std::thread::Builder::new().name("update-check".into()).spawn(move || me.run_check(true));
    }

    /// Downloads and installs a release the person chose to install.
    pub fn install(&self, r: Release) {
        let me = self.clone();
        let _ = std::thread::Builder::new().name("update-install".into()).spawn(move || {
            {
                let mut s = me.lock();
                if s.busy {
                    return;
                }
                s.busy = true;
                s.manual = true;
            }
            me.download_and_install(r);
            me.lock().busy = false;
        });
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, phase: Phase) {
        self.lock().phase = phase;
        self.ctx.request_repaint();
    }

    fn notice(&self, msg: String) {
        self.lock().notice = Some(msg);
        self.ctx.request_repaint();
    }

    fn run_check(&self, manual: bool) {
        let cfg = {
            let mut s = self.lock();
            // Leave a finished install alone: it only waits for a restart.
            if s.busy || (!manual && s.installed.is_some()) {
                return;
            }
            s.busy = true;
            s.manual = manual;
            s.config.clone()
        };
        if manual {
            self.set(Phase::Checking);
        }
        match latest() {
            Err(e) => {
                if manual {
                    self.set(Phase::Idle);
                    self.notice(format!("Couldn't check for updates: {e}"));
                }
            }
            Ok(r) if !is_newer(&r.version, CURRENT) => {
                if manual {
                    self.set(Phase::Idle);
                    self.notice(format!("PlanDeck {CURRENT} is the latest version."));
                }
            }
            Ok(r) if !manual && r.version == cfg.skip => {}
            Ok(mut r) => {
                let done = self.lock().installed.clone();
                if let Some(done) = done.filter(|d| d.version == r.version) {
                    self.set(Phase::Installed(done));
                    self.lock().busy = false;
                    return;
                }
                r.can_install = r.asset.is_some() && install_target().is_ok();
                if cfg.auto_install && r.can_install {
                    self.download_and_install(r);
                } else {
                    self.set(Phase::Available(r));
                }
            }
        }
        self.lock().busy = false;
    }

    fn download_and_install(&self, r: Release) {
        let manual = self.lock().manual;
        self.set(Phase::Downloading { version: r.version.clone(), got: 0, total: 0 });
        match self.fetch_and_place(&r) {
            Ok(()) => {
                self.lock().installed = Some(r.clone());
                self.set(Phase::Installed(r));
            }
            // A background install that fails falls back to an offer; the person sees why if
            // they try again.
            Err(e) if !manual => {
                eprintln!("update: {e}");
                self.set(Phase::Available(r));
            }
            Err(e) => self.set(Phase::Failed { msg: e, release: Some(r) }),
        }
    }

    fn fetch_and_place(&self, r: &Release) -> Result<(), String> {
        let version = r.version.clone();
        fetch_and_place(r, |got, total| {
            self.lock().phase = Phase::Downloading { version: version.clone(), got, total };
            self.ctx.request_repaint();
        })
    }
}

/// Downloads the release's build for this system, checks it and puts it in place.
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
    let work = std::env::temp_dir().join(format!("plandeck-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("Couldn't make a folder for the download: {e}"))?;
    let file = work.join(&name);
    let res = std::fs::write(&file, &bytes).map_err(|e| format!("Couldn't save the download: {e}")).and_then(|_| place(&target, &file, &work, &r.version));
    let _ = std::fs::remove_dir_all(&work);
    res
}

/// `plandeck --self-update`: checks for a new version and installs it, without opening a window.
pub fn self_update_cli() -> Result<String, String> {
    if let Some(m) = managed_by() {
        return Err(m.into());
    }
    if disabled_by_env() {
        return Err("updates are turned off (PLANDECK_NO_UPDATES)".into());
    }
    cleanup();
    let r = latest().map_err(|e| format!("couldn't check for updates: {e}"))?;
    if !is_newer(&r.version, CURRENT) {
        return Ok(format!("PlanDeck {CURRENT} is the latest version."));
    }
    install_target()?;
    eprintln!("Installing PlanDeck {} (this is {CURRENT})", r.version);
    fetch_and_place(&r, |_, _| {})?;
    Ok(format!("PlanDeck {} is installed; it runs the next time PlanDeck starts.", r.version))
}

fn disabled_by_env() -> bool {
    std::env::var_os("PLANDECK_NO_UPDATES").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Set when something else keeps this copy up to date (the Microsoft Store or Scoop): says what to
/// use instead, and PlanDeck doesn't look for updates or replace its own files.
pub fn managed_by() -> Option<&'static str> {
    if from_store() {
        Some("PlanDeck was installed from the Microsoft Store, which keeps it up to date.")
    } else if from_scoop() {
        Some("PlanDeck was installed with Scoop; run \"scoop update plandeck\" to update it.")
    } else {
        None
    }
}

/// Installed from the Microsoft Store (an MSIX package): a packaged app may not replace its own files.
#[cfg(target_os = "windows")]
pub fn from_store() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentPackageFullName(len: *mut u32, name: *mut u16) -> i32;
    }
    const APPMODEL_ERROR_NO_PACKAGE: i32 = 15700;
    let mut len = 0u32;
    // SAFETY: with a zero length the call only reports the size the name needs.
    let r = unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) };
    r != APPMODEL_ERROR_NO_PACKAGE
}

#[cfg(not(target_os = "windows"))]
pub fn from_store() -> bool {
    false
}

/// Installed with Scoop: it runs from <scoop>\apps\plandeck\<version>, where Scoop also keeps the
/// manifest it installed from. Replacing the program there would leave Scoop out of step.
fn from_scoop() -> bool {
    cfg!(target_os = "windows")
        && std::env::current_exe().ok().and_then(|exe| exe.parent().map(scoop_dir)).unwrap_or(false)
}

fn scoop_dir(dir: &Path) -> bool {
    let app = dir.parent();
    app.and_then(Path::parent).and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case("apps"))
        && dir.join("manifest.json").is_file()
        && dir.join("install.json").is_file()
}

// ---------------------------------------------------------------------------
// Network
// ---------------------------------------------------------------------------

fn agent(roots: ureq::tls::RootCerts) -> ureq::Agent {
    use ureq::tls::{TlsConfig, TlsProvider};
    let provider = if cfg!(any(target_os = "windows", target_os = "macos")) { TlsProvider::NativeTls } else { TlsProvider::Rustls };
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().provider(provider).root_certs(roots).build())
        .user_agent(format!("PlanDeck/{CURRENT}"))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(15 * 60)))
        .build()
        .into()
}

fn net_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(403) | ureq::Error::StatusCode(429) => "GitHub is limiting requests; try again in a while.".into(),
        ureq::Error::StatusCode(404) => "no release found.".into(),
        ureq::Error::StatusCode(c) => format!("the server answered {c}."),
        ureq::Error::Io(e) => format!("{e}."),
        ureq::Error::HostNotFound => "no internet connection.".into(),
        e => format!("{e}."),
    }
}

/// GET over HTTPS, trusting the system's certificates (so networks that inspect HTTPS with their own
/// certificate work). A Linux system without certificates falls back to Mozilla's list.
fn get(url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    use ureq::tls::RootCerts;
    match agent(RootCerts::PlatformVerifier).get(url).header("Accept", accept).call() {
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        Err(ureq::Error::Rustls(_)) => agent(RootCerts::WebPki).get(url).header("Accept", accept).call().map_err(net_err),
        r => r.map_err(net_err),
    }
}

/// Downloads a file into memory, reporting (bytes so far, total) as it goes.
fn get_bytes(url: &str, limit: u64, mut progress: impl FnMut(u64, u64)) -> Result<Vec<u8>, String> {
    let mut resp = get(url, "application/octet-stream")?;
    let total = resp.body().content_length().unwrap_or(0);
    if total > limit {
        return Err("The download is larger than expected.".into());
    }
    let mut out = Vec::with_capacity(total as usize);
    let mut reader = resp.body_mut().with_config().limit(limit).reader();
    let mut buf = vec![0u8; 64 * 1024];
    let mut last = std::time::Instant::now();
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("The download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if last.elapsed() > Duration::from_millis(100) {
            progress(out.len() as u64, total);
            last = std::time::Instant::now();
        }
    }
    progress(out.len() as u64, total);
    Ok(out)
}

/// The latest published release.
fn latest() -> Result<Release, String> {
    let feed = std::env::var("PLANDECK_UPDATE_FEED").unwrap_or_else(|_| FEED.to_string());
    let mut resp = get(&feed, "application/vnd.github+json")?;
    let text = resp.body_mut().read_to_string().map_err(|e| format!("{e}."))?;
    parse_release(&text, asset_suffix())
}

fn parse_release(json: &str, suffix: Option<&str>) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| "the release information couldn't be read.".to_string())?;
    let tag = v["tag_name"].as_str().ok_or("the release has no version.")?;
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    parse_version(&version).ok_or_else(|| format!("'{tag}' isn't a version number."))?;
    let page = v["html_url"].as_str().unwrap_or("https://github.com/mertmr/plandeck/releases/latest").to_string();
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    let find = |pred: &dyn Fn(&str) -> bool| {
        assets.iter().find_map(|a| {
            let name = a["name"].as_str()?;
            let url = a["browser_download_url"].as_str()?;
            pred(name).then(|| (url.to_string(), name.to_string()))
        })
    };
    let asset = suffix.and_then(|suf| find(&|n: &str| n.starts_with("PlanDeck-") && n.ends_with(suf)));
    let sums = find(&|n: &str| n == SUMS_FILE).map(|x| x.0);
    Ok(Release { version, page, asset, sums, can_install: false })
}

/// The ends of the release file names installed copies download, for macOS, Windows and Linux.
/// The release scripts must keep writing these (a test checks them).
const MACOS_SUFFIX: &str = "-macos-universal.zip";
const WINDOWS_SUFFIX: &str = "-windows-x64.exe";
const LINUX_SUFFIX: &str = "-linux-x64.tar.gz";
const SUMS_FILE: &str = "SHA256SUMS.txt";

/// The end of the release file name for this system.
fn asset_suffix() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some(MACOS_SUFFIX)
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some(WINDOWS_SUFFIX)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(LINUX_SUFFIX)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Versions and checksums
// ---------------------------------------------------------------------------

fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    // "1.2.3", ignoring anything after a '-' or '+' (pre-release or build labels)
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|x| x.parse::<u64>());
    let v = (it.next()?.ok()?, it.next().unwrap_or(Ok(0)).ok()?, it.next().unwrap_or(Ok(0)).ok()?);
    it.next().is_none().then_some(v)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn expected_sha256(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let hash = it.next()?;
        let file = it.next()?.trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_string())
    })
}

fn hex_sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// Installing
// ---------------------------------------------------------------------------

/// What gets replaced: the .app bundle on macOS, the program file elsewhere.
pub fn install_target() -> Result<PathBuf, String> {
    if let Some(m) = managed_by() {
        return Err(m.into());
    }
    if cfg!(debug_assertions) {
        return Err("This is a development build; it isn't updated automatically.".into());
    }
    let exe = std::env::current_exe().map_err(|e| format!("Couldn't find PlanDeck's own file: {e}"))?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let s = exe.to_string_lossy().replace('\\', "/");
    if s.contains("/target/release/") || s.contains("/target/debug/") || s.contains("/target/x86_64") || s.contains("/target/aarch64") {
        return Err("This copy was built from source; it isn't updated automatically.".into());
    }
    let target = if cfg!(target_os = "macos") {
        let app = exe.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app")).ok_or("PlanDeck isn't running from PlanDeck.app.")?;
        if s.contains("/AppTranslocation/") {
            return Err("Move PlanDeck to the Applications folder first, then it can update itself.".into());
        }
        app.to_path_buf()
    } else {
        exe
    };
    let dir = target.parent().ok_or("PlanDeck's folder couldn't be found.")?;
    if !writable(dir) {
        return Err(format!("PlanDeck can't write to {}, so it can't replace itself there.", dir.display()));
    }
    Ok(target)
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".plandeck-write-test-{}", std::process::id()));
    let ok = std::fs::File::create(&probe).and_then(|mut f| f.write_all(b"x")).is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Removes what an earlier update left behind.
fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        if cfg!(target_os = "windows") {
            let _ = std::fs::remove_file(old_name(&exe));
        }
        if let Some(dir) = exe.parent() {
            let _ = std::fs::remove_file(dir.join(".plandeck.new"));
        }
    }
}

fn old_name(exe: &Path) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

#[cfg(unix)]
fn run(cmd: &str, args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let out = std::process::Command::new(cmd).args(args).output().map_err(|e| format!("Couldn't run {cmd}: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!("{cmd} failed: {}", text.trim()))
    }
}

/// Puts the downloaded build in place of `target`.
#[cfg(target_os = "macos")]
fn place(target: &Path, download: &Path, _work: &Path, version: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    let parent = target.parent().ok_or("no folder")?;
    // Unpack next to the app so the final step is a rename on the same disk.
    let stage = parent.join(format!(".PlanDeck-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    let res = (|| {
        run("ditto", &[OsStr::new("-x"), OsStr::new("-k"), download.as_os_str(), stage.as_os_str()])?;
        let new_app = stage.join("PlanDeck.app");
        if !new_app.join("Contents/MacOS/plandeck").exists() {
            return Err("The download doesn't contain PlanDeck.app.".to_string());
        }
        // The new app has to be intact, signed by the same developer as this one, and the version
        // the release says it is.
        run("codesign", &[OsStr::new("--verify"), OsStr::new("--deep"), OsStr::new("--strict"), new_app.as_os_str()])
            .map_err(|_| "The downloaded app's signature isn't valid. Nothing was changed.".to_string())?;
        let team = |p: &Path| run("codesign", &[OsStr::new("-dv"), OsStr::new("--verbose=2"), p.as_os_str()]).ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("TeamIdentifier=").map(|x| x.trim().to_string()))).filter(|t| t != "not set");
        if let Some(mine) = team(target) {
            if team(&new_app).as_deref() != Some(mine.as_str()) {
                return Err("The downloaded app isn't signed by PlanDeck's developer. Nothing was changed.".into());
            }
        }
        let plist = new_app.join("Contents/Info.plist");
        let v = run("plutil", &[OsStr::new("-extract"), OsStr::new("CFBundleShortVersionString"), OsStr::new("raw"), plist.as_os_str()]).unwrap_or_default();
        if v.trim() != version {
            return Err(format!("The download is version {} instead of {version}. Nothing was changed.", v.trim()));
        }
        swap(target, &new_app)
    })();
    let _ = std::fs::remove_dir_all(&stage);
    res
}

/// Moves `new` to `target`, keeping the old one until the new one is in place.
#[cfg(target_os = "macos")]
fn swap(target: &Path, new: &Path) -> Result<(), String> {
    let old = target.with_file_name(format!(".PlanDeck-old-{}.app", std::process::id()));
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(target, &old).map_err(|e| format!("Couldn't move the old version aside: {e}"))?;
    if let Err(e) = std::fs::rename(new, target) {
        let _ = std::fs::rename(&old, target);
        return Err(format!("Couldn't put the new version in place: {e}"));
    }
    // The running program keeps its open files; the old bundle can go.
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

#[cfg(target_os = "windows")]
fn place(target: &Path, download: &Path, _work: &Path, _version: &str) -> Result<(), String> {
    // Windows won't overwrite a running program, but it can rename it: the old file is renamed
    // to PlanDeck.exe.old (removed at the next start) and the new one takes its name.
    let new = target.with_file_name(".plandeck.new");
    std::fs::copy(download, &new).map_err(|e| format!("Couldn't copy the new version: {e}"))?;
    let old = old_name(target);
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(target, &old) {
        let _ = std::fs::remove_file(&new);
        return Err(format!("Couldn't move the old version aside: {e}"));
    }
    if let Err(e) = std::fs::rename(&new, target) {
        let _ = std::fs::rename(&old, target);
        let _ = std::fs::remove_file(&new);
        return Err(format!("Couldn't put the new version in place: {e}"));
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn place(target: &Path, download: &Path, work: &Path, _version: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt;
    let out = work.join("unpacked");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    run("tar", &[OsStr::new("-xzf"), download.as_os_str(), OsStr::new("-C"), out.as_os_str()])?;
    let bin = out.join("PlanDeck").join("plandeck");
    if !bin.is_file() {
        return Err("The download doesn't contain the plandeck program.".into());
    }
    // Copy next to the program, then rename over it: the running program keeps the old file.
    let new = target.with_file_name(".plandeck.new");
    std::fs::copy(&bin, &new).map_err(|e| format!("Couldn't copy the new version: {e}"))?;
    let _ = std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755));
    std::fs::rename(&new, target).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("Couldn't put the new version in place: {e}")
    })
}

#[cfg(not(any(unix, target_os = "windows")))]
fn place(_: &Path, _: &Path, _: &Path, _: &str) -> Result<(), String> {
    Err("Updates aren't supported on this system.".into())
}

/// Starts the installed version once this one has quit, opening `file` if given.
pub fn relaunch(file: Option<&Path>) -> Result<(), String> {
    let target = install_target()?;
    let mut cmd;
    if cfg!(target_os = "macos") {
        // Wait for this process to end so macOS opens the new app rather than focusing this one.
        cmd = std::process::Command::new("/bin/sh");
        cmd.arg("-c").arg(r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; shift; exec /usr/bin/open "$@""#).arg("sh").arg(std::process::id().to_string());
        if let Some(f) = file {
            cmd.arg("-a").arg(&target).arg(f);
        } else {
            cmd.arg(&target);
        }
    } else {
        cmd = std::process::Command::new(&target);
        if let Some(f) = file {
            cmd.arg(f);
        }
    }
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| format!("Couldn't start the new version: {e}"))
}

pub fn open_page(url: &str) {
    let _ = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("0.1.4", "0.1.3"));
        assert!(is_newer("0.2.0", "0.1.13"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.1.3", "0.1.3"));
        assert!(!is_newer("0.1.2", "0.1.3"));
        assert!(!is_newer("garbage", "0.1.3"));
        assert!(!is_newer("0.1.4.5", "0.1.3"));
        assert!(is_newer("0.1.4-beta", "0.1.3"));
    }

    #[test]
    fn scoop_folder() {
        let root = std::env::temp_dir().join(format!("plandeck-scoop-test-{}", std::process::id()));
        let dir = root.join("Apps").join("plandeck").join("current");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!scoop_dir(&dir));
        std::fs::write(dir.join("manifest.json"), "{}").unwrap();
        std::fs::write(dir.join("install.json"), "{}").unwrap();
        assert!(scoop_dir(&dir));
        let elsewhere = root.join("Downloads").join("PlanDeck");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("manifest.json"), "{}").unwrap();
        std::fs::write(elsewhere.join("install.json"), "{}").unwrap();
        assert!(!scoop_dir(&elsewhere));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sums() {
        let s = "868f9e6ef29839a2aa77d08d9a4ecce5efe15270a5733e47aca0a49b2d02e566  PlanDeck-v0.1.3-windows-x64.exe\n\
                 30773f24450d43304182d34a09163d4c51d0651590e86a49588a73ae5a46df03 *PlanDeck-v0.1.3-windows-x64.zip\n";
        assert_eq!(expected_sha256(s, "PlanDeck-v0.1.3-windows-x64.zip").as_deref(), Some("30773f24450d43304182d34a09163d4c51d0651590e86a49588a73ae5a46df03"));
        assert!(expected_sha256(s, "PlanDeck-v0.1.3-linux-x64.tar.gz").is_none());
        assert_eq!(hex_sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn release_json() {
        let j = r#"{"tag_name":"v0.1.4","html_url":"https://github.com/mertmr/plandeck/releases/tag/v0.1.4","assets":[
            {"name":"PlanDeck-v0.1.4-linux-x64.tar.gz","browser_download_url":"https://x/l.tgz"},
            {"name":"PlanDeck-v0.1.4-macos-universal.zip","browser_download_url":"https://x/m.zip"},
            {"name":"PlanDeck-v0.1.4-macos-universal.dmg","browser_download_url":"https://x/m.dmg"},
            {"name":"PlanDeck-v0.1.4-windows-x64.exe","browser_download_url":"https://x/w.exe"},
            {"name":"SHA256SUMS.txt","browser_download_url":"https://x/s.txt"}]}"#;
        let r = parse_release(j, Some("-macos-universal.zip")).unwrap();
        assert_eq!(r.version, "0.1.4");
        assert_eq!(r.asset, Some(("https://x/m.zip".into(), "PlanDeck-v0.1.4-macos-universal.zip".into())));
        assert_eq!(r.sums.as_deref(), Some("https://x/s.txt"));
        assert_eq!(parse_release(j, Some("-windows-x64.exe")).unwrap().asset.unwrap().1, "PlanDeck-v0.1.4-windows-x64.exe");
        assert!(parse_release(j, None).unwrap().asset.is_none());
        assert!(parse_release(r#"{"tag_name":"latest"}"#, None).is_err());
    }

    /// Installed copies only find an update whose files are named the way they expect.
    #[test]
    fn release_scripts_write_the_files_updates_look_for() {
        let scripts = [
            (MACOS_SUFFIX, include_str!("../packaging/macos/package.sh")),
            (WINDOWS_SUFFIX, include_str!("../mise-tasks/dist/windows")),
            (LINUX_SUFFIX, include_str!("../mise-tasks/dist/linux")),
        ];
        for (suffix, script) in scripts {
            let stem = suffix.rsplit_once('.').map_or(suffix, |x| x.0).trim_end_matches(".tar");
            let ext = &suffix[stem.len()..];
            assert!(script.contains(&format!("PlanDeck-v$version{stem}")), "a release script no longer writes PlanDeck-v<version>{suffix}");
            assert!(script.contains(ext), "a release script no longer writes a {ext} file");
        }
        // the checksums file: written by `mise run dist`, published by `mise run release`
        assert!(include_str!("../mise.toml").contains(&format!("> {SUMS_FILE}")));
        assert!(include_str!("../mise-tasks/release").contains(&format!("dist/PlanDeck-\"$tag\"-* dist/{SUMS_FILE}")));
    }
}
