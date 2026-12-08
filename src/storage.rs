//! Where files are read and written.
//!
//! The desktop app uses the file system. The browser build has none, so there:
//! - a file the person opens is held in memory under its name (`/opened/<name>`),
//! - saving a project downloads it,
//! - the settings and the copy of unsaved work (under [`DATA_DIR`]) live in the browser's
//!   local storage, so they are still there the next time the page opens.

use std::io;
use std::path::Path;

pub use imp::*;

/// Write a file in one step: on the desktop the bytes go to a temporary file next to `path`
/// that then replaces it, so a failed save (or a crash) never leaves half a file behind. A
/// symbolic link stays a link and the file it points to is replaced; the file keeps its
/// permissions.
pub fn write_replacing(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if cfg!(target_arch = "wasm32") {
        return write(path, bytes);
    }
    // through a symbolic link to the file it points to (which may not exist yet)
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)
            .or_else(|_| std::fs::read_link(path).map(|t| path.parent().unwrap_or(Path::new("")).join(t)))?,
        _ => path.to_path_buf(),
    };
    let ext = target.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = target.with_extension(format!("{ext}.saving"));
    let perms = std::fs::metadata(&target).ok().map(|m| m.permissions());
    fn write_synced(tmp: &Path, bytes: &[u8], perms: Option<std::fs::Permissions>) -> io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(tmp)?;
        f.write_all(bytes)?;
        if let Some(p) = perms {
            f.set_permissions(p)?;
        }
        // on the disk before it replaces the file, or a crash could leave an empty file
        f.sync_all()
    }
    write_synced(&tmp, bytes, perms).and_then(|_| std::fs::rename(&tmp, &target)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    // and the rename itself (the file is saved either way)
    #[cfg(unix)]
    if let Some(dir) = target.parent() {
        let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
        let _ = std::fs::File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_link_stays_a_link_and_the_file_keeps_its_permissions() {
        let dir = std::env::temp_dir().join(format!("plandeck_storage_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, link) = (dir.join("plan.xml"), dir.join("link.xml"));
        std::fs::write(&file, b"old").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        write_replacing(&link, b"new").unwrap();
        let kept = std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink();
        let (text, mode) = (std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().permissions().mode() & 0o777);
        let leftovers = std::fs::read_dir(&dir).unwrap().count();
        std::fs::remove_dir_all(&dir).ok();
        assert!(kept);
        assert_eq!((text.as_slice(), mode), (&b"new"[..], 0o640));
        assert_eq!(leftovers, 2, "no temporary file is left");
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::io;
    use std::path::Path;

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    pub fn exists(path: &Path) -> bool {
        path.exists()
    }

    pub fn remove(path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    pub fn create_dir_all(path: &Path) {
        let _ = std::fs::create_dir_all(path);
    }

    /// The browser build runs on a Mac (the desktop build knows this when it is compiled).
    pub fn on_mac() -> bool {
        false
    }

    /// The desktop system the browser runs on (the desktop app is already on one).
    pub fn desktop_os() -> Option<&'static str> {
        None
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::io;
    use std::path::{Path, PathBuf};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;

    /// Settings and the copy of unsaved work are kept in local storage under these paths.
    pub const DATA_DIR: &str = "/plandeck-data";

    thread_local! {
        /// Files opened in this session, by path.
        static FILES: RefCell<HashMap<PathBuf, Vec<u8>>> = Default::default();
        /// Files picked in the browser's file chooser, waiting to be opened, with what for.
        static PICKED: RefCell<Vec<(&'static str, PathBuf)>> = Default::default();
        /// The project has unsaved changes (the browser asks before leaving the page).
        static UNSAVED: Cell<bool> = const { Cell::new(false) };
        static UNLOAD_HOOKED: Cell<bool> = const { Cell::new(false) };
        /// For drawing the next frame once a picked file has been read.
        static CTX: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
        /// A share link pasted into the address bar of the open page, waiting to be opened.
        static SHARED: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    /// Called once at start-up.
    pub fn init(ctx: &egui::Context) {
        CTX.set(Some(ctx.clone()));
        // Pasting a share link into the address bar of the open page only changes its `#`
        // part: the page isn't loaded again, so it has to notice.
        if let Some(window) = web_sys::window() {
            let on_hash = Closure::<dyn Fn()>::new(|| {
                if let Some(h) = page_hash().filter(|h| crate::share::is_share_link(h)) {
                    SHARED.set(Some(h));
                    CTX.with_borrow(|c| c.as_ref().map(|c| c.request_repaint()));
                }
            });
            let _ = window.add_event_listener_with_callback("hashchange", on_hash.as_ref().unchecked_ref());
            on_hash.forget();
        }
    }

    /// The `#` part of the page's address, with the `#`.
    pub fn page_hash() -> Option<String> {
        web_sys::window()?.location().hash().ok().filter(|h| !h.is_empty())
    }

    /// The page's address without its `#` part.
    pub fn page_address() -> Option<String> {
        let href = web_sys::window()?.location().href().ok()?;
        Some(href.split('#').next().unwrap_or(&href).to_string())
    }

    /// A share link that arrived in the address bar since the last call.
    pub fn take_shared_link() -> Option<String> {
        SHARED.take()
    }

    fn js_err(e: JsValue) -> io::Error {
        io::Error::other(e.as_string().unwrap_or_else(|| format!("{e:?}")))
    }

    fn local_storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    fn is_data(path: &Path) -> bool {
        path.starts_with(DATA_DIR)
    }

    fn key(path: &Path) -> String {
        format!("plandeck:{}", path.to_string_lossy())
    }

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        let found = if is_data(path) {
            local_storage().and_then(|s| s.get_item(&key(path)).ok().flatten()).map(String::into_bytes)
        } else {
            FILES.with_borrow(|f| f.get(path).cloned())
        };
        found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "file not found"))
    }

    /// Settings go to local storage; anything else is a project being saved, which downloads.
    pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
        if is_data(path) {
            let s = local_storage().ok_or_else(|| io::Error::other("the browser's storage isn't available"))?;
            return s.set_item(&key(path), &String::from_utf8_lossy(bytes)).map_err(js_err);
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "project".into());
        download(&name, bytes)?;
        FILES.with_borrow_mut(|f| f.insert(path.to_path_buf(), bytes.to_vec()));
        Ok(())
    }

    pub fn exists(path: &Path) -> bool {
        if is_data(path) {
            local_storage().and_then(|s| s.get_item(&key(path)).ok().flatten()).is_some()
        } else {
            FILES.with_borrow(|f| f.contains_key(path))
        }
    }

    pub fn remove(path: &Path) {
        if is_data(path) {
            if let Some(s) = local_storage() {
                let _ = s.remove_item(&key(path));
            }
        } else {
            FILES.with_borrow_mut(|f| f.remove(path));
        }
    }

    pub fn create_dir_all(_: &Path) {}

    /// The page is open on a Mac, where shortcuts use ⌘ rather than Ctrl.
    pub fn on_mac() -> bool {
        thread_local! {
            static MAC: bool = web_sys::window().and_then(|w| w.navigator().user_agent().ok()).is_some_and(|ua| ua.contains("Mac"));
        }
        MAC.with(|m| *m)
    }

    /// The desktop system the page is open on, for offering the desktop app: "macOS",
    /// "Windows" or "Linux". None on phones and tablets, which it doesn't run on.
    pub fn desktop_os() -> Option<&'static str> {
        let nav = web_sys::window()?.navigator();
        let ua = nav.user_agent().ok()?;
        // iPads say "Macintosh" but have a touch screen
        let touch = nav.max_touch_points() > 1;
        if ["iPhone", "iPad", "Android", "Mobile"].iter().any(|m| ua.contains(m)) {
            None
        } else if ua.contains("Windows") {
            Some("Windows")
        } else if ua.contains("Mac") && !touch {
            Some("macOS")
        } else if ua.contains("Linux") && !ua.contains("CrOS") {
            Some("Linux")
        } else {
            None
        }
    }

    /// Keep a file the person opened (picked or dropped on the page); returns its path.
    pub fn add_file(name: &str, bytes: Vec<u8>) -> PathBuf {
        let path = PathBuf::from("/opened").join(name);
        FILES.with_borrow_mut(|f| f.insert(path.clone(), bytes));
        path
    }

    /// Hand `bytes` to the browser as a download named `name`.
    pub fn download(name: &str, bytes: &[u8]) -> io::Result<()> {
        let window = web_sys::window().ok_or_else(|| io::Error::other("no browser window"))?;
        let document = window.document().ok_or_else(|| io::Error::other("no page"))?;
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type("application/octet-stream");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).map_err(js_err)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js_err)?;
        let a: web_sys::HtmlAnchorElement = document.create_element("a").map_err(js_err)?.unchecked_into();
        a.set_href(&url);
        a.set_download(name);
        a.click();
        // Let the download start before the address is released.
        let revoke = Closure::once_into_js(move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 60_000);
        Ok(())
    }

    /// Show the browser's file chooser. The chosen file turns up in [`take_picked`] with
    /// `purpose` ("open", "compare", ...).
    pub fn pick_file(accept: &str, purpose: &'static str) {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
        let Ok(input) = document.create_element("input") else { return };
        let input: web_sys::HtmlInputElement = input.unchecked_into();
        input.set_type("file");
        input.set_accept(accept);
        let picked = input.clone();
        let on_change = Closure::once_into_js(move || {
            if let Some(file) = picked.files().and_then(|l| l.get(0)) {
                read_picked(file, purpose);
            }
        });
        input.set_onchange(Some(on_change.unchecked_ref()));
        input.click();
    }

    /// Read a file picked or dropped on the page; it turns up in [`take_picked`].
    pub fn read_picked(file: web_sys::File, purpose: &'static str) {
        wasm_bindgen_futures::spawn_local(async move {
            let Ok(buf) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await else { return };
            let path = add_file(&file.name(), js_sys::Uint8Array::new(&buf).to_vec());
            PICKED.with_borrow_mut(|p| p.push((purpose, path)));
            CTX.with_borrow(|c| c.as_ref().map(|c| c.request_repaint()));
        });
    }

    /// Files picked since the last call.
    pub fn take_picked() -> Vec<(&'static str, PathBuf)> {
        PICKED.with_borrow_mut(std::mem::take)
    }

    /// While there are unsaved changes, the browser asks before the page is closed or reloaded.
    pub fn set_unsaved(unsaved: bool) {
        UNSAVED.set(unsaved);
        if UNLOAD_HOOKED.replace(true) {
            return;
        }
        let Some(window) = web_sys::window() else { return };
        let handler = Closure::<dyn Fn(web_sys::BeforeUnloadEvent)>::new(|e: web_sys::BeforeUnloadEvent| {
            if UNSAVED.get() {
                e.prevent_default();
                e.set_return_value("");
            }
        });
        let _ = window.add_event_listener_with_callback("beforeunload", handler.as_ref().unchecked_ref());
        handler.forget();
    }

    pub fn set_title(title: &str) {
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            d.set_title(title);
        }
    }

    pub fn open_page(url: &str) {
        if let Some(w) = web_sys::window() {
            let _ = w.open_with_url_and_target(url, "_blank");
        }
    }
}
