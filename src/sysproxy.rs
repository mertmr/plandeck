//! System proxy lookup (macOS CFNetwork, Windows WinHTTP) for update downloads.

use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route { Direct, Proxy(String) }

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

pub fn routes(url: &str) -> Vec<Route> {
    let mut out = system_routes(url);
    out.dedup();
    if !out.contains(&Route::Direct) { out.push(Route::Direct); }
    out
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_routes(_: &str) -> Vec<Route> { Vec::new() }
#[cfg(target_os = "macos")]
fn system_routes(url: &str) -> Vec<Route> { mac::routes(url).unwrap_or_default() }
#[cfg(target_os = "windows")]
use win::routes as system_routes;

#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn proxy_address(s: &str) -> Option<String> {
    let s = s.trim().strip_prefix("http://").unwrap_or(s.trim());
    if s.contains("://") { return None; }
    let s = s.split('/').next().unwrap_or("");
    let (host, port) = if let Some(v6) = s.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        (format!("[{h}]"), after.strip_prefix(':'))
    } else if let Some((h, p)) = s.rsplit_once(':') {
        (h.to_string(), Some(p))
    } else {
        (s.to_string(), None)
    };
    if host.is_empty() || host == "[]" { return None; }
    let port: u16 = port.map_or(Some(80), |p| p.parse().ok())?;
    Some(format!("http://{host}:{port}"))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn host_and_scheme(url: &str) -> (String, &str) {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let host = auth.strip_prefix('[').map_or_else(|| auth.split(':').next().unwrap_or(""), |v| v.split(']').next().unwrap_or(""));
    (host.to_ascii_lowercase(), scheme)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn split_win(s: &str) -> impl Iterator<Item = &str> { s.split([';', ' ', '\t', '\r', '\n']).filter(|e| !e.is_empty()) }

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_windows_list(list: &str, scheme: &str) -> Vec<Route> {
    split_win(list).filter_map(|e| match e.split_once('=') {
        Some((s, addr)) if s.eq_ignore_ascii_case(scheme) => proxy_address(addr),
        Some(_) => None,
        None => proxy_address(e),
    }).map(Route::Proxy).collect()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_bypass(list: &str, host: &str) -> bool {
    split_win(list).any(|p| if p.eq_ignore_ascii_case("<local>") { !host.contains('.') } else { wildcard(&p.to_ascii_lowercase(), host) })
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn wildcard(pattern: &str, text: &str) -> bool {
    let Some((first, after)) = pattern.split_once('*') else { return pattern == text };
    let Some(mut rest) = text.strip_prefix(first) else { return false };
    let (mid, last) = after.rsplit_once('*').map_or(("", after), |(m, l)| (m, l));
    for part in mid.split('*').filter(|p| !p.is_empty()) {
        let Some(i) = rest.find(part) else { return false };
        rest = &rest[i + part.len()..];
    }
    rest.ends_with(last)
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{proxy_address, Route, LOOKUP_TIMEOUT};
    use core_foundation_sys::{
        array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef},
        base::{kCFAllocatorDefault, CFEqual, CFGetTypeID, CFIndex, CFRelease, CFTypeRef},
        dictionary::{CFDictionaryGetValue, CFDictionaryRef},
        error::CFErrorRef,
        number::{kCFNumberSInt32Type, CFNumberGetTypeID, CFNumberGetValue, CFNumberRef},
        runloop::{CFRunLoopAddSource, CFRunLoopGetCurrent, CFRunLoopRemoveSource, CFRunLoopRunInMode, CFRunLoopSourceInvalidate, CFRunLoopSourceRef},
        string::{kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringGetCString, CFStringGetTypeID, CFStringRef},
        url::{CFURLCreateWithBytes, CFURLGetTypeID, CFURLRef},
    };
    use std::{ffi::{c_void, CStr}, time::Instant};

    type PacCb = extern "C" fn(*mut c_void, CFArrayRef, CFErrorRef);
    #[repr(C)]
    struct ClientContext { version: CFIndex, info: *mut c_void, retain: Option<extern "C" fn(*const c_void) -> *const c_void>, release: Option<extern "C" fn(*const c_void)>, desc: Option<extern "C" fn(*const c_void) -> CFStringRef> }

    #[link(name = "CFNetwork", kind = "framework")]
    extern "C" {
        fn CFNetworkCopySystemProxySettings() -> CFDictionaryRef;
        fn CFNetworkCopyProxiesForURL(url: CFURLRef, settings: CFDictionaryRef) -> CFArrayRef;
        fn CFNetworkExecuteProxyAutoConfigurationURL(pac: CFURLRef, target: CFURLRef, cb: PacCb, ctx: *mut ClientContext) -> CFRunLoopSourceRef;
        fn CFNetworkExecuteProxyAutoConfigurationScript(script: CFStringRef, target: CFURLRef, cb: PacCb, ctx: *mut ClientContext) -> CFRunLoopSourceRef;
        static kCFProxyTypeKey: CFStringRef;
        static kCFProxyHostNameKey: CFStringRef;
        static kCFProxyPortNumberKey: CFStringRef;
        static kCFProxyAutoConfigurationURLKey: CFStringRef;
        static kCFProxyAutoConfigurationJavaScriptKey: CFStringRef;
        static kCFProxyTypeNone: CFStringRef;
        static kCFProxyTypeHTTP: CFStringRef;
        static kCFProxyTypeHTTPS: CFStringRef;
        static kCFProxyTypeAutoConfigurationURL: CFStringRef;
        static kCFProxyTypeAutoConfigurationJavaScript: CFStringRef;
    }

    struct Owned(CFTypeRef);
    impl Owned { fn new<T>(p: *const T) -> Option<Self> { (!p.is_null()).then_some(Self(p as CFTypeRef)) } }
    impl Drop for Owned { fn drop(&mut self) { unsafe { CFRelease(self.0) } } }

    unsafe fn get(d: CFDictionaryRef, k: CFStringRef) -> CFTypeRef { CFDictionaryGetValue(d, k as *const c_void) as CFTypeRef }
    unsafe fn typed(v: CFTypeRef, tid: core_foundation_sys::base::CFTypeID) -> Option<CFTypeRef> { (!v.is_null() && CFGetTypeID(v) == tid).then_some(v) }
    unsafe fn is(v: CFTypeRef, k: CFStringRef) -> bool { !v.is_null() && CFEqual(v, k as CFTypeRef) != 0 }
    unsafe fn entries(list: CFArrayRef) -> Vec<CFDictionaryRef> { (0..CFArrayGetCount(list)).map(|i| CFArrayGetValueAtIndex(list, i) as CFDictionaryRef).filter(|d| !d.is_null()).collect() }

    pub fn routes(url: &str) -> Option<Vec<Route>> {
        // SAFETY: objects are null/type-checked and released via Owned.
        unsafe {
            let target = Owned::new(CFURLCreateWithBytes(kCFAllocatorDefault, url.as_ptr(), url.len() as CFIndex, kCFStringEncodingUTF8, std::ptr::null()))?;
            let settings = Owned::new(CFNetworkCopySystemProxySettings())?;
            let list = Owned::new(CFNetworkCopyProxiesForURL(target.0 as CFURLRef, settings.0 as CFDictionaryRef))?;
            let mut out = Vec::new();
            for e in entries(list.0 as CFArrayRef) {
                let kind = get(e, kCFProxyTypeKey);
                if is(kind, kCFProxyTypeAutoConfigurationURL) {
                    if let Some(p) = typed(get(e, kCFProxyAutoConfigurationURLKey), CFURLGetTypeID()) {
                        out.extend(run_pac(|cb, ctx| CFNetworkExecuteProxyAutoConfigurationURL(p as CFURLRef, target.0 as CFURLRef, cb, ctx)));
                    }
                } else if is(kind, kCFProxyTypeAutoConfigurationJavaScript) {
                    if let Some(js) = typed(get(e, kCFProxyAutoConfigurationJavaScriptKey), CFStringGetTypeID()) {
                        out.extend(run_pac(|cb, ctx| CFNetworkExecuteProxyAutoConfigurationScript(js as CFStringRef, target.0 as CFURLRef, cb, ctx)));
                    }
                } else {
                    out.extend(route_of(e));
                }
            }
            Some(out)
        }
    }

    unsafe fn route_of(e: CFDictionaryRef) -> Option<Route> {
        let kind = get(e, kCFProxyTypeKey);
        if is(kind, kCFProxyTypeNone) { return Some(Route::Direct); }
        if !is(kind, kCFProxyTypeHTTP) && !is(kind, kCFProxyTypeHTTPS) { return None; }
        let host = cf_str(get(e, kCFProxyHostNameKey))?;
        let mut port: i32 = 80;
        if let Some(p) = typed(get(e, kCFProxyPortNumberKey), CFNumberGetTypeID()) {
            CFNumberGetValue(p as CFNumberRef, kCFNumberSInt32Type, &mut port as *mut i32 as *mut c_void);
        }
        let host = if host.contains(':') { format!("[{host}]") } else { host };
        proxy_address(&format!("{host}:{port}")).map(Route::Proxy)
    }

    unsafe fn cf_str(s: CFTypeRef) -> Option<String> {
        let s = typed(s, CFStringGetTypeID())?;
        let mut buf = [0u8; 1024];
        (CFStringGetCString(s as CFStringRef, buf.as_mut_ptr() as *mut _, buf.len() as CFIndex, kCFStringEncodingUTF8) != 0)
            .then(|| CStr::from_ptr(buf.as_ptr() as *const _).to_str().ok().map(str::to_string))?
    }

    struct Answer { done: bool, routes: Vec<Route> }
    extern "C" fn answered(client: *mut c_void, proxies: CFArrayRef, error: CFErrorRef) {
        // SAFETY: `client` points to `Answer` on `run_pac`'s stack until run loop stops.
        unsafe {
            let a = &mut *(client as *mut Answer);
            a.done = true;
            if error.is_null() && !proxies.is_null() { a.routes = entries(proxies).into_iter().filter_map(|e| route_of(e)).collect(); }
        }
    }

    unsafe fn run_pac(start: impl FnOnce(PacCb, *mut ClientContext) -> CFRunLoopSourceRef) -> Vec<Route> {
        let mut ans = Answer { done: false, routes: Vec::new() };
        let mut ctx: ClientContext = std::mem::zeroed();
        ctx.info = &mut ans as *mut Answer as *mut c_void;
        let Some(src) = Owned::new(start(answered, &mut ctx)) else { return Vec::new() };
        let Some(mode) = Owned::new(CFStringCreateWithBytes(kCFAllocatorDefault, b"PlanDeckProxyLookup".as_ptr(), 19, kCFStringEncodingUTF8, 0)) else {
            CFRunLoopSourceInvalidate(src.0 as CFRunLoopSourceRef);
            return Vec::new();
        };
        let (rl, s, m) = (CFRunLoopGetCurrent(), src.0 as CFRunLoopSourceRef, mode.0 as CFStringRef);
        CFRunLoopAddSource(rl, s, m);
        let deadline = Instant::now() + LOOKUP_TIMEOUT;
        while !ans.done {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() { break; }
            CFRunLoopRunInMode(m, left.as_secs_f64(), 1);
        }
        CFRunLoopRemoveSource(rl, s, m);
        CFRunLoopSourceInvalidate(s);
        ans.routes
    }
}

#[cfg(target_os = "windows")]
mod win {
    use super::{host_and_scheme, parse_windows_list, windows_bypass, Route, LOOKUP_TIMEOUT};
    use std::ffi::c_void;

    #[repr(C)]
    struct IeProxyConfig { auto_detect: i32, auto_config_url: *mut u16, proxy: *mut u16, proxy_bypass: *mut u16 }
    #[repr(C)]
    struct AutoProxyOptions { flags: u32, auto_detect_flags: u32, auto_config_url: *const u16, reserved: *mut c_void, reserved2: u32, auto_logon: i32 }
    #[repr(C)]
    struct ProxyInfo { access_type: u32, proxy: *mut u16, proxy_bypass: *mut u16 }

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpGetIEProxyConfigForCurrentUser(cfg: *mut IeProxyConfig) -> i32;
        fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> *mut c_void;
        fn WinHttpSetTimeouts(h: *mut c_void, r: i32, c: i32, s: i32, rv: i32) -> i32;
        fn WinHttpGetProxyForUrl(h: *mut c_void, url: *const u16, opts: *mut AutoProxyOptions, info: *mut ProxyInfo) -> i32;
        fn WinHttpCloseHandle(h: *mut c_void) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" { fn GlobalFree(mem: *mut c_void) -> *mut c_void; }

    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

    unsafe fn take(p: *mut u16) -> Option<String> {
        if p.is_null() { return None; }
        let len = (0..).take_while(|&i| *p.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        GlobalFree(p as *mut c_void);
        Some(s)
    }

    pub fn routes(url: &str) -> Vec<Route> {
        let (host, scheme) = host_and_scheme(url);
        // SAFETY: structs match WinHTTP layouts; returned buffers are freed once via `take`.
        unsafe {
            let mut ie: IeProxyConfig = std::mem::zeroed();
            if WinHttpGetIEProxyConfigForCurrentUser(&mut ie) == 0 { return Vec::new(); }
            let (pac, manual, bypass) = (take(ie.auto_config_url), take(ie.proxy), take(ie.proxy_bypass).unwrap_or_default());
            if ie.auto_detect != 0 || pac.is_some() {
                if let Some(r) = auto_proxy(url, scheme, ie.auto_detect != 0, pac.as_deref()) { return r; }
            }
            match manual {
                Some(_) if windows_bypass(&bypass, &host) => vec![Route::Direct],
                Some(list) => parse_windows_list(&list, scheme),
                None => Vec::new(),
            }
        }
    }

    unsafe fn auto_proxy(url: &str, scheme: &str, detect: bool, pac_url: Option<&str>) -> Option<Vec<Route>> {
        let session = WinHttpOpen(wide("PlanDeck").as_ptr(), 1, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() { return None; }
        let ms = LOOKUP_TIMEOUT.as_millis() as i32;
        WinHttpSetTimeouts(session, ms, ms, ms, ms);
        let pac = pac_url.map(wide);
        let mut opts: AutoProxyOptions = std::mem::zeroed();
        opts.flags = if pac.is_some() { 2 } else { 0 } | if detect { 1 } else { 0 };
        opts.auto_detect_flags = if detect { 3 } else { 0 };
        opts.auto_config_url = pac.as_ref().map_or(std::ptr::null(), |p| p.as_ptr());
        opts.auto_logon = 1;
        let mut info: ProxyInfo = std::mem::zeroed();
        let ok = WinHttpGetProxyForUrl(session, wide(url).as_ptr(), &mut opts, &mut info) != 0;
        WinHttpCloseHandle(session);
        if !ok { return None; }
        let (list, _) = (take(info.proxy), take(info.proxy_bypass));
        Some(match (info.access_type, list) {
            (3, Some(list)) => parse_windows_list(&list, scheme),
            _ => vec![Route::Direct],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_addresses() {
        for (inp, want) in [
            ("127.0.0.1:54450", Some("http://127.0.0.1:54450")),
            ("http://proxy.corp:8080/", Some("http://proxy.corp:8080")),
            ("proxy.corp", Some("http://proxy.corp:80")),
            ("[::1]:3128", Some("http://[::1]:3128")),
            ("socks5://h:1", None), ("h:notaport", None), ("", None),
        ] { assert_eq!(proxy_address(inp).as_deref(), want); }
    }

    #[test]
    fn windows_lists() {
        let p = |s: &str| Route::Proxy(s.to_string());
        assert_eq!(parse_windows_list("proxy:8080", "https"), vec![p("http://proxy:8080")]);
        assert_eq!(parse_windows_list("http=a:1;https=b:2;socks=c:3", "https"), vec![p("http://b:2")]);
        assert_eq!(parse_windows_list("a:1; b:2", "http"), vec![p("http://a:1"), p("http://b:2")]);
        assert!(parse_windows_list("socks=c:3", "https").is_empty());
    }

    #[test]
    fn windows_bypass_lists() {
        for (list, host, want) in [
            ("<local>", "intranet", true), ("<local>", "github.com", false),
            ("*.corp.example;10.*", "build.corp.example", true), ("*.corp.example;10.*", "10.1.2.3", true),
            ("*.corp.example;10.*", "github.com", false), ("GitHub.com", "github.com", true),
        ] { assert_eq!(windows_bypass(list, host), want); }
    }

    #[test]
    fn hosts_and_schemes() {
        assert_eq!(host_and_scheme("https://Example.com:8443/x?y"), ("example.com".to_string(), "https"));
        assert_eq!(host_and_scheme("http://u:p@[::1]:80/"), ("::1".to_string(), "http"));
    }

    #[test]
    fn always_ends_direct() { assert_eq!(routes("https://github.com/").last(), Some(&Route::Direct)); }
}
