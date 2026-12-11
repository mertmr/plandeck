//! Handle macOS Finder "open documents" Apple events via `application:openURLs:`.

use std::{path::PathBuf, ptr::NonNull, sync::{Mutex, OnceLock}};
use block2::RcBlock;
use objc2::{ffi, runtime::{AnyObject, Imp, Sel}, sel, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSApplicationWillFinishLaunchingNotification};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSURL};

static PENDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CTX: OnceLock<egui::Context> = OnceLock::new();

pub fn install() {
    let block = RcBlock::new(|_: NonNull<NSNotification>| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(del) = NSApplication::sharedApplication(mtm).delegate() else { return };
        let obj: &AnyObject = (*del).as_ref();
        let cls = obj.class();
        if cls.responds_to(sel!(application:openURLs:)) { return; }
        // SAFETY: `open_urls` matches `-(void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls` ("v@:@@").
        unsafe {
            let imp: Imp = std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSArray<NSURL>), Imp>(open_urls);
            ffi::class_addMethod(cls as *const _ as *mut _, sel!(application:openURLs:), imp, c"v@:@@".as_ptr());
        }
    });
    // SAFETY: notification runs on the main thread; observer lives for process lifetime.
    let obs = unsafe { NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(NSApplicationWillFinishLaunchingNotification), None, None, &block) };
    std::mem::forget(obs);
}

pub fn set_context(ctx: &egui::Context) { let _ = CTX.set(ctx.clone()); }
pub fn take() -> Vec<PathBuf> { std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner())) }

unsafe extern "C-unwind" fn open_urls(_: *mut AnyObject, _: Sel, _: *mut AnyObject, urls: *mut NSArray<NSURL>) {
    let Some(urls) = (unsafe { urls.as_ref() }) else { return };
    let paths: Vec<PathBuf> = urls.iter().filter_map(|u| u.to_file_path()).collect();
    if paths.is_empty() { return; }
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
    if let Some(ctx) = CTX.get() { ctx.request_repaint(); }
}
