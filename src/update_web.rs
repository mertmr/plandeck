//! Updates in the browser build: the page always serves the newest version, so there is nothing
//! to check for or install. This keeps the same interface as the desktop updater (update.rs).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// The version of this build.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_PAGE: &str = "https://github.com/mertmr/plandeck/releases/latest";

const ON_THE_WEB: &str = "This is PlanDeck on the web, which is always the newest version.";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub page: String,
    pub can_install: bool,
}

#[allow(dead_code)]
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

#[derive(Clone)]
pub struct Updater {
    notice: Rc<RefCell<Option<String>>>,
}

impl Updater {
    pub fn inert(_: &egui::Context) -> Updater {
        Updater { notice: Default::default() }
    }

    pub fn start(ctx: &egui::Context, _auto_install: bool, _skip: String) -> Updater {
        Updater::inert(ctx)
    }

    pub fn phase(&self) -> Phase {
        Phase::Idle
    }

    pub fn take_notice(&self) -> Option<String> {
        self.notice.borrow_mut().take()
    }

    pub fn offered(&self) -> Option<Release> {
        None
    }

    pub fn set_config(&self, _auto_install: bool, _skip: &str) {}

    pub fn dismiss(&self) {}

    pub fn check_now(&self) {
        *self.notice.borrow_mut() = Some(ON_THE_WEB.into());
    }

    pub fn install(&self, _: Release) {}
}

pub fn managed_by() -> Option<&'static str> {
    Some(ON_THE_WEB)
}

pub fn relaunch(_: Option<&Path>) -> Result<(), String> {
    Err("Reload the page to restart PlanDeck.".into())
}

pub fn open_page(url: &str) {
    crate::storage::open_page(url);
}
