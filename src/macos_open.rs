//! Files opened from Finder (double-click, "Open With", dropping on the Dock icon) reach a macOS
//! app as an "open documents" Apple event, not as command-line arguments. winit's application
//! delegate doesn't answer that event, so AppKit falls back to its own document system and shows
//! "PlanDeck cannot open files in the 'Project file' format". This gives the delegate an
//! `application:openURLs:` method that queues the files; the app opens them on its next frame
//! (see `take`).

use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::{Mutex, OnceLock};

use block2::RcBlock;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{ffi, sel, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSApplicationWillFinishLaunchingNotification};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSURL};

static PENDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Call before the event loop starts. The delegate is added to once the app is about to finish
/// launching: winit has set it by then, and AppKit hasn't yet handled the files the app was
/// launched with.
pub fn install() {
    let center = NSNotificationCenter::defaultCenter();
    let block = RcBlock::new(|_: NonNull<NSNotification>| add_open_urls());
    // SAFETY: the block runs on the main thread (no queue given; the notification is posted there).
    let observer = unsafe { center.addObserverForName_object_queue_usingBlock(Some(NSApplicationWillFinishLaunchingNotification), None, None, &block) };
    // The observer stays for the life of the app.
    std::mem::forget(observer);
}

/// Lets a file opened while the app is idle wake it up.
pub fn set_context(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
}

/// The files macOS asked the app to open since the last call.
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()))
}

fn add_open_urls() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else { return };
    let obj: &AnyObject = (*delegate).as_ref();
    let cls = obj.class();
    if cls.responds_to(sel!(application:openURLs:)) {
        return;
    }
    // SAFETY: `open_urls` matches `-(void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls`,
    // and "v@:@@" is that signature's type encoding.
    unsafe {
        let imp: Imp = std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSArray<NSURL>), Imp>(open_urls);
        ffi::class_addMethod(cls as *const _ as *mut _, sel!(application:openURLs:), imp, c"v@:@@".as_ptr());
    }
}

unsafe extern "C-unwind" fn open_urls(_this: *mut AnyObject, _cmd: Sel, _app: *mut AnyObject, urls: *mut NSArray<NSURL>) {
    let Some(urls) = (unsafe { urls.as_ref() }) else { return };
    let paths: Vec<PathBuf> = urls.iter().filter_map(|u| u.to_file_path()).collect();
    if paths.is_empty() {
        return;
    }
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}
