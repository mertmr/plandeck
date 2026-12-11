//! File storage: filesystem on desktop; in-memory, downloads, and local storage under [`DATA_DIR`] in the browser.

use std::{io, path::Path};
pub use imp::*;

/// Write atomically on desktop (via a sibling temp file, preserving symlinks and permissions).
pub fn write_replacing(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if cfg!(target_arch = "wasm32") { return write(path, bytes); }
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)
            .or_else(|_| std::fs::read_link(path).map(|t| path.parent().unwrap_or(Path::new("")).join(t)))?,
        _ => path.to_path_buf(),
    };
    let tmp = target.with_extension(format!("{}.saving", target.extension().map(|e| e.to_string_lossy()).unwrap_or_default()));
    let perms = std::fs::metadata(&target).ok().map(|m| m.permissions());
    (|| -> io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        io::Write::write_all(&mut f, bytes)?;
        if let Some(p) = perms { f.set_permissions(p)?; }
        f.sync_all()
    })().and_then(|_| std::fs::rename(&tmp, &target)).inspect_err(|_| { let _ = std::fs::remove_file(&tmp); })?;
    #[cfg(unix)]
    if let Some(d) = target.parent() {
        let _ = std::fs::File::open(if d.as_os_str().is_empty() { Path::new(".") } else { d }).and_then(|f| f.sync_all());
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn a_link_stays_a_link_and_the_file_keeps_its_permissions() {
        let dir = std::env::temp_dir().join(format!("plandeck_storage_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (file, link) = (dir.join("plan.xml"), dir.join("link.xml"));
        fs::write(&file, b"old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        write_replacing(&link, b"new").unwrap();
        let kept = fs::symlink_metadata(&link).unwrap().file_type().is_symlink();
        let (text, mode) = (fs::read(&file).unwrap(), fs::metadata(&file).unwrap().permissions().mode() & 0o777);
        let leftovers = fs::read_dir(&dir).unwrap().count();
        fs::remove_dir_all(&dir).ok();
        assert!(kept);
        assert_eq!((text.as_slice(), mode), (&b"new"[..], 0o640));
        assert_eq!(leftovers, 2, "no temporary file is left");
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::{io, path::Path};
    pub fn read(path: &Path) -> io::Result<Vec<u8>> { std::fs::read(path) }
    pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> { std::fs::write(path, bytes) }
    pub fn exists(path: &Path) -> bool { path.exists() }
    pub fn remove(path: &Path) { let _ = std::fs::remove_file(path); }
    pub fn create_dir_all(path: &Path) { let _ = std::fs::create_dir_all(path); }
    pub fn on_mac() -> bool { false }
    pub fn desktop_os() -> Option<&'static str> { None }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use std::{cell::{Cell, RefCell}, collections::HashMap, io, path::{Path, PathBuf}};
    use wasm_bindgen::{prelude::*, JsCast};

    pub const DATA_DIR: &str = "/plandeck-data";

    thread_local! {
        static FILES: RefCell<HashMap<PathBuf, Vec<u8>>> = Default::default();
        static PICKED: RefCell<Vec<(&'static str, PathBuf)>> = Default::default();
        static UNSAVED: Cell<bool> = const { Cell::new(false) };
        static UNLOAD_HOOKED: Cell<bool> = const { Cell::new(false) };
        static CTX: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
        static SHARED: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    fn win() -> Option<web_sys::Window> { web_sys::window() }
    fn repaint() { CTX.with_borrow(|c| { if let Some(c) = c { c.request_repaint(); } }); }
    fn js_err(e: JsValue) -> io::Error { io::Error::other(e.as_string().unwrap_or_else(|| format!("{e:?}"))) }
    fn local_storage() -> Option<web_sys::Storage> { win()?.local_storage().ok()? }
    fn ls_get(path: &Path) -> Option<String> { local_storage()?.get_item(&key(path)).ok()? }
    fn is_data(path: &Path) -> bool { path.starts_with(DATA_DIR) }
    fn key(path: &Path) -> String { format!("plandeck:{}", path.to_string_lossy()) }
    fn listen(event: &str, f: impl Fn(JsValue) + 'static) {
        let Some(w) = win() else { return };
        let cb = Closure::<dyn Fn(JsValue)>::new(f);
        let _ = w.add_event_listener_with_callback(event, cb.as_ref().unchecked_ref());
        cb.forget();
    }

    pub fn init(ctx: &egui::Context) {
        CTX.set(Some(ctx.clone()));
        listen("hashchange", |_| if let Some(h) = page_hash().filter(|h| crate::share::is_share_link(h)) { SHARED.set(Some(h)); repaint(); });
    }

    pub fn page_hash() -> Option<String> { win()?.location().hash().ok().filter(|h| !h.is_empty()) }
    pub fn page_address() -> Option<String> { Some(win()?.location().href().ok()?.split('#').next()?.to_string()) }
    pub fn take_shared_link() -> Option<String> { SHARED.take() }
    pub fn take_picked() -> Vec<(&'static str, PathBuf)> { PICKED.with_borrow_mut(std::mem::take) }
    pub fn create_dir_all(_: &Path) {}
    pub fn set_title(title: &str) { if let Some(d) = win().and_then(|w| w.document()) { d.set_title(title); } }
    pub fn open_page(url: &str) { if let Some(w) = win() { let _ = w.open_with_url_and_target(url, "_blank"); } }
    pub fn exists(path: &Path) -> bool { if is_data(path) { ls_get(path).is_some() } else { FILES.with_borrow(|f| f.contains_key(path)) } }
    pub fn remove(path: &Path) { if is_data(path) { if let Some(s) = local_storage() { let _ = s.remove_item(&key(path)); } } else { FILES.with_borrow_mut(|f| f.remove(path)); } }
    pub fn add_file(name: &str, bytes: Vec<u8>) -> PathBuf { let p = PathBuf::from("/opened").join(name); FILES.with_borrow_mut(|f| f.insert(p.clone(), bytes)); p }
    pub fn on_mac() -> bool { thread_local! { static MAC: bool = win().and_then(|w| w.navigator().user_agent().ok()).is_some_and(|ua| ua.contains("Mac")); } MAC.with(|m| *m) }

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        let found = if is_data(path) { ls_get(path).map(String::into_bytes) } else { FILES.with_borrow(|f| f.get(path).cloned()) };
        found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "file not found"))
    }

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

    pub fn desktop_os() -> Option<&'static str> {
        let nav = win()?.navigator();
        let ua = nav.user_agent().ok()?;
        if ["iPhone", "iPad", "Android", "Mobile"].iter().any(|m| ua.contains(m)) { None }
        else if ua.contains("Windows") { Some("Windows") }
        else if ua.contains("Mac") && nav.max_touch_points() <= 1 { Some("macOS") }
        else if ua.contains("Linux") && !ua.contains("CrOS") { Some("Linux") } else { None }
    }

    pub fn download(name: &str, bytes: &[u8]) -> io::Result<()> {
        let w = win().ok_or_else(|| io::Error::other("no browser window"))?;
        let doc = w.document().ok_or_else(|| io::Error::other("no page"))?;
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type("application/octet-stream");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&js_sys::Array::of1(&js_sys::Uint8Array::from(bytes)), &opts).map_err(js_err)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js_err)?;
        let a: web_sys::HtmlAnchorElement = doc.create_element("a").map_err(js_err)?.unchecked_into();
        a.set_href(&url); a.set_download(name); a.click();
        let revoke = Closure::once_into_js(move || { let _ = web_sys::Url::revoke_object_url(&url); });
        let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 60_000);
        Ok(())
    }

    pub fn pick_file(accept: &str, purpose: &'static str) {
        let Some(el) = win().and_then(|w| w.document()).and_then(|d| d.create_element("input").ok()) else { return };
        let input: web_sys::HtmlInputElement = el.unchecked_into();
        input.set_type("file"); input.set_accept(accept);
        let picked = input.clone();
        let cb = Closure::once_into_js(move || { if let Some(f) = picked.files().and_then(|l| l.get(0)) { read_picked(f, purpose); } });
        input.set_onchange(Some(cb.unchecked_ref())); input.click();
    }

    pub fn read_picked(file: web_sys::File, purpose: &'static str) {
        wasm_bindgen_futures::spawn_local(async move {
            let Ok(buf) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await else { return };
            PICKED.with_borrow_mut(|p| p.push((purpose, add_file(&file.name(), js_sys::Uint8Array::new(&buf).to_vec()))));
            repaint();
        });
    }

    pub fn set_unsaved(unsaved: bool) {
        UNSAVED.set(unsaved);
        if UNLOAD_HOOKED.replace(true) { return; }
        listen("beforeunload", |e| if UNSAVED.get() {
            let e: web_sys::BeforeUnloadEvent = e.unchecked_into();
            e.prevent_default(); e.set_return_value("");
        });
    }
}
