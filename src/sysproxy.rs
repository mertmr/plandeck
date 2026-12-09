//! The proxies the system's network settings name for a web address, so update downloads take the
//! same way out as the browser: on macOS and Windows that includes running a proxy auto-config
//! (PAC) file, as many company networks only let traffic out through their proxy.
//!
//! Elsewhere (Linux) the system has no common setting; the HTTP_PROXY / HTTPS_PROXY / ALL_PROXY
//! variables, which the HTTP client reads itself, are the convention there.

use std::time::Duration;

/// One way to reach a web address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Direct,
    /// An HTTP proxy, as "http://host:port".
    Proxy(String),
}

/// Longest wait for the system to work out the proxy (fetching and running a PAC file).
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

/// The ways to try for `url`, in order. Always ends with a direct connection, so a proxy that is
/// down or a PAC file that can't be read never stops updates on a network that doesn't need them.
pub fn routes(url: &str) -> Vec<Route> {
    let mut out = system_routes(url);
    out.dedup();
    if !out.contains(&Route::Direct) {
        out.push(Route::Direct);
    }
    out
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_routes(_url: &str) -> Vec<Route> {
    Vec::new()
}

/// "host:port" (or a full address) as a proxy address, if it names a host.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn proxy_address(s: &str) -> Option<String> {
    let s = s.trim();
    let s = s.strip_prefix("http://").unwrap_or(s);
    if s.contains("://") {
        return None;
    }
    // A trailing slash or path isn't part of a proxy's address.
    let s = s.split('/').next().unwrap_or("");
    let (host, port) = match s.strip_prefix('[') {
        Some(v6) => {
            let (h, after) = v6.split_once(']')?;
            (format!("[{h}]"), after.strip_prefix(':'))
        }
        None => match s.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (s.to_string(), None),
        },
    };
    if host.is_empty() || host == "[]" {
        return None;
    }
    let port: u16 = match port {
        Some(p) => p.parse().ok()?,
        None => 80,
    };
    Some(format!("http://{host}:{port}"))
}

/// The host and scheme of a web address ("https://Example.com:8443/x" gives ("example.com", "https")).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn host_and_scheme(url: &str) -> (String, &str) {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    (host.to_ascii_lowercase(), scheme)
}

/// Windows' proxy list for `scheme`: entries split by ';' or spaces, each either "host:port" (any
/// scheme) or "scheme=host:port". SOCKS entries are left out, as the HTTP client can't use them.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_windows_list(list: &str, scheme: &str) -> Vec<Route> {
    list.split([';', ' ', '\t', '\r', '\n'])
        .filter(|e| !e.is_empty())
        .filter_map(|e| match e.split_once('=') {
            Some((s, addr)) if s.eq_ignore_ascii_case(scheme) => proxy_address(addr),
            Some(_) => None,
            None => proxy_address(e),
        })
        .map(Route::Proxy)
        .collect()
}

/// Whether Windows' bypass list (";"-separated: "*.corp.example", "10.*", "<local>") skips the
/// proxy for `host`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_bypass(list: &str, host: &str) -> bool {
    list.split([';', ' ', '\t', '\r', '\n']).map(str::trim).filter(|p| !p.is_empty()).any(|p| {
        if p.eq_ignore_ascii_case("<local>") {
            !host.contains('.')
        } else {
            wildcard(&p.to_ascii_lowercase(), host)
        }
    })
}

/// `*` matches any run of characters; everything else matches itself.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn wildcard(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else { return false };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else { return rest.is_empty() };
    for part in middle {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

// ---------------------------------------------------------------------------
// macOS: CFNetwork reads the network settings and runs PAC files.
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn system_routes(url: &str) -> Vec<Route> {
    mac::routes(url).unwrap_or_default()
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{proxy_address, Route, LOOKUP_TIMEOUT};
    use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
    use core_foundation_sys::base::{kCFAllocatorDefault, CFEqual, CFGetTypeID, CFIndex, CFRelease, CFTypeRef};
    use core_foundation_sys::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
    use core_foundation_sys::error::CFErrorRef;
    use core_foundation_sys::number::{kCFNumberSInt32Type, CFNumberGetTypeID, CFNumberGetValue, CFNumberRef};
    use core_foundation_sys::runloop::{
        CFRunLoopAddSource, CFRunLoopGetCurrent, CFRunLoopRemoveSource, CFRunLoopRunInMode, CFRunLoopSourceInvalidate,
        CFRunLoopSourceRef,
    };
    use core_foundation_sys::string::{
        kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringGetCString, CFStringGetTypeID, CFStringRef,
    };
    use core_foundation_sys::url::{CFURLCreateWithBytes, CFURLGetTypeID, CFURLRef};
    use std::ffi::c_void;
    use std::time::Instant;

    type PacCallback = extern "C" fn(client: *mut c_void, proxies: CFArrayRef, error: CFErrorRef);

    /// CFStreamClientContext, with the optional callbacks optional.
    #[repr(C)]
    struct ClientContext {
        version: CFIndex,
        info: *mut c_void,
        retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
        release: Option<extern "C" fn(*const c_void)>,
        copy_description: Option<extern "C" fn(*const c_void) -> CFStringRef>,
    }

    #[link(name = "CFNetwork", kind = "framework")]
    extern "C" {
        fn CFNetworkCopySystemProxySettings() -> CFDictionaryRef;
        fn CFNetworkCopyProxiesForURL(url: CFURLRef, settings: CFDictionaryRef) -> CFArrayRef;
        fn CFNetworkExecuteProxyAutoConfigurationURL(
            pac: CFURLRef,
            target: CFURLRef,
            cb: PacCallback,
            ctx: *mut ClientContext,
        ) -> CFRunLoopSourceRef;
        fn CFNetworkExecuteProxyAutoConfigurationScript(
            script: CFStringRef,
            target: CFURLRef,
            cb: PacCallback,
            ctx: *mut ClientContext,
        ) -> CFRunLoopSourceRef;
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

    /// Releases a Core Foundation object it owns when dropped.
    struct Owned(CFTypeRef);
    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: made by a Create or Copy call, so this holds one reference to give back.
                unsafe { CFRelease(self.0) }
            }
        }
    }

    pub fn routes(url: &str) -> Option<Vec<Route>> {
        // SAFETY: each object is checked for null and type before use; the Owned wrappers release
        // what the Create and Copy calls return.
        unsafe {
            let target = CFURLCreateWithBytes(kCFAllocatorDefault, url.as_ptr(), url.len() as CFIndex, kCFStringEncodingUTF8, std::ptr::null());
            if target.is_null() {
                return None;
            }
            let _t = Owned(target as CFTypeRef);
            let settings = CFNetworkCopySystemProxySettings();
            if settings.is_null() {
                return None;
            }
            let _s = Owned(settings as CFTypeRef);
            let list = CFNetworkCopyProxiesForURL(target, settings);
            if list.is_null() {
                return None;
            }
            let _l = Owned(list as CFTypeRef);
            let mut out = Vec::new();
            for entry in entries(list) {
                let kind = CFDictionaryGetValue(entry, kCFProxyTypeKey as *const c_void) as CFTypeRef;
                if is(kind, kCFProxyTypeAutoConfigurationURL) {
                    let pac = CFDictionaryGetValue(entry, kCFProxyAutoConfigurationURLKey as *const c_void) as CFTypeRef;
                    if !pac.is_null() && CFGetTypeID(pac) == CFURLGetTypeID() {
                        out.extend(run_pac(|cb, ctx| CFNetworkExecuteProxyAutoConfigurationURL(pac as CFURLRef, target, cb, ctx)));
                    }
                } else if is(kind, kCFProxyTypeAutoConfigurationJavaScript) {
                    let js = CFDictionaryGetValue(entry, kCFProxyAutoConfigurationJavaScriptKey as *const c_void) as CFTypeRef;
                    if !js.is_null() && CFGetTypeID(js) == CFStringGetTypeID() {
                        out.extend(run_pac(|cb, ctx| CFNetworkExecuteProxyAutoConfigurationScript(js as CFStringRef, target, cb, ctx)));
                    }
                } else {
                    out.extend(route_of(entry));
                }
            }
            Some(out)
        }
    }

    unsafe fn entries(list: CFArrayRef) -> Vec<CFDictionaryRef> {
        (0..CFArrayGetCount(list)).map(|i| CFArrayGetValueAtIndex(list, i) as CFDictionaryRef).filter(|d| !d.is_null()).collect()
    }

    unsafe fn is(value: CFTypeRef, key: CFStringRef) -> bool {
        !value.is_null() && CFEqual(value, key as CFTypeRef) != 0
    }

    /// A direct or HTTP(S) proxy entry; SOCKS and FTP proxies give nothing.
    unsafe fn route_of(entry: CFDictionaryRef) -> Option<Route> {
        let kind = CFDictionaryGetValue(entry, kCFProxyTypeKey as *const c_void) as CFTypeRef;
        if is(kind, kCFProxyTypeNone) {
            return Some(Route::Direct);
        }
        if !is(kind, kCFProxyTypeHTTP) && !is(kind, kCFProxyTypeHTTPS) {
            return None;
        }
        let host = string(CFDictionaryGetValue(entry, kCFProxyHostNameKey as *const c_void) as CFTypeRef)?;
        let port = CFDictionaryGetValue(entry, kCFProxyPortNumberKey as *const c_void) as CFTypeRef;
        let mut n: i32 = 80;
        if !port.is_null() && CFGetTypeID(port) == CFNumberGetTypeID() {
            CFNumberGetValue(port as CFNumberRef, kCFNumberSInt32Type, &mut n as *mut i32 as *mut c_void);
        }
        let host = if host.contains(':') { format!("[{host}]") } else { host };
        proxy_address(&format!("{host}:{n}")).map(Route::Proxy)
    }

    unsafe fn string(s: CFTypeRef) -> Option<String> {
        if s.is_null() || CFGetTypeID(s) != CFStringGetTypeID() {
            return None;
        }
        let mut buf = vec![0u8; 1024];
        if CFStringGetCString(s as CFStringRef, buf.as_mut_ptr() as *mut _, buf.len() as CFIndex, kCFStringEncodingUTF8) == 0 {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8(buf[..end].to_vec()).ok()
    }

    /// What the PAC answered, filled in by the callback.
    struct Answer {
        done: bool,
        routes: Vec<Route>,
    }

    extern "C" fn answered(client: *mut c_void, proxies: CFArrayRef, error: CFErrorRef) {
        // SAFETY: `client` is the Answer that run_pac keeps alive until the run loop stops; the list
        // is only read here, during the callback.
        unsafe {
            let a = &mut *(client as *mut Answer);
            a.done = true;
            if error.is_null() && !proxies.is_null() {
                a.routes = entries(proxies).into_iter().filter_map(|e| route_of(e)).collect();
            }
        }
    }

    /// Starts a PAC run on this thread's run loop and waits for its answer, up to LOOKUP_TIMEOUT.
    unsafe fn run_pac(start: impl FnOnce(PacCallback, *mut ClientContext) -> CFRunLoopSourceRef) -> Vec<Route> {
        let mut answer = Answer { done: false, routes: Vec::new() };
        let mut ctx = ClientContext {
            version: 0,
            info: &mut answer as *mut Answer as *mut c_void,
            retain: None,
            release: None,
            copy_description: None,
        };
        let source = start(answered, &mut ctx);
        if source.is_null() {
            return Vec::new();
        }
        let _src = Owned(source as CFTypeRef);
        // A mode of its own, so only this run is serviced while waiting.
        let name = b"PlanDeckProxyLookup";
        let mode = CFStringCreateWithBytes(kCFAllocatorDefault, name.as_ptr(), name.len() as CFIndex, kCFStringEncodingUTF8, 0);
        if mode.is_null() {
            CFRunLoopSourceInvalidate(source);
            return Vec::new();
        }
        let _m = Owned(mode as CFTypeRef);
        let rl = CFRunLoopGetCurrent();
        CFRunLoopAddSource(rl, source, mode);
        let deadline = Instant::now() + LOOKUP_TIMEOUT;
        while !answer.done {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            CFRunLoopRunInMode(mode, left.as_secs_f64(), 1);
        }
        CFRunLoopRemoveSource(rl, source, mode);
        CFRunLoopSourceInvalidate(source);
        std::mem::take(&mut answer.routes)
    }
}

// ---------------------------------------------------------------------------
// Windows: WinHTTP reads the Internet Options settings and runs PAC files.
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
fn system_routes(url: &str) -> Vec<Route> {
    win::routes(url)
}

#[cfg(target_os = "windows")]
mod win {
    use super::{host_and_scheme, parse_windows_list, windows_bypass, Route, LOOKUP_TIMEOUT};
    use std::ffi::c_void;

    #[repr(C)]
    struct IeProxyConfig {
        auto_detect: i32,
        auto_config_url: *mut u16,
        proxy: *mut u16,
        proxy_bypass: *mut u16,
    }

    #[repr(C)]
    struct AutoProxyOptions {
        flags: u32,
        auto_detect_flags: u32,
        auto_config_url: *const u16,
        reserved: *mut c_void,
        reserved2: u32,
        auto_logon_if_challenged: i32,
    }

    #[repr(C)]
    struct ProxyInfo {
        access_type: u32,
        proxy: *mut u16,
        proxy_bypass: *mut u16,
    }

    const ACCESS_TYPE_NO_PROXY: u32 = 1;
    const ACCESS_TYPE_NAMED_PROXY: u32 = 3;
    const AUTOPROXY_AUTO_DETECT: u32 = 1;
    const AUTOPROXY_CONFIG_URL: u32 = 2;
    const AUTO_DETECT_TYPE_DHCP: u32 = 1;
    const AUTO_DETECT_TYPE_DNS_A: u32 = 2;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpGetIEProxyConfigForCurrentUser(cfg: *mut IeProxyConfig) -> i32;
        fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> *mut c_void;
        fn WinHttpSetTimeouts(h: *mut c_void, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
        fn WinHttpGetProxyForUrl(h: *mut c_void, url: *const u16, opts: *mut AutoProxyOptions, info: *mut ProxyInfo) -> i32;
        fn WinHttpCloseHandle(h: *mut c_void) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalFree(mem: *mut c_void) -> *mut c_void;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Reads a string WinHTTP allocated, and frees it.
    unsafe fn take(p: *mut u16) -> Option<String> {
        if p.is_null() {
            return None;
        }
        let len = (0..).take_while(|&i| *p.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        GlobalFree(p as *mut c_void);
        Some(s)
    }

    pub fn routes(url: &str) -> Vec<Route> {
        let (host, scheme) = host_and_scheme(url);
        // SAFETY: the structs match WinHTTP's layouts; every string it returns is read and freed
        // once by `take`, and the session handle is closed.
        unsafe {
            let mut ie = IeProxyConfig { auto_detect: 0, auto_config_url: std::ptr::null_mut(), proxy: std::ptr::null_mut(), proxy_bypass: std::ptr::null_mut() };
            if WinHttpGetIEProxyConfigForCurrentUser(&mut ie) == 0 {
                return Vec::new();
            }
            let pac_url = take(ie.auto_config_url);
            let manual = take(ie.proxy);
            let bypass = take(ie.proxy_bypass).unwrap_or_default();
            if ie.auto_detect != 0 || pac_url.is_some() {
                if let Some(r) = auto_proxy(url, ie.auto_detect != 0, pac_url.as_deref()) {
                    return r;
                }
            }
            match manual {
                Some(_) if windows_bypass(&bypass, &host) => vec![Route::Direct],
                Some(list) => parse_windows_list(&list, scheme),
                None => Vec::new(),
            }
        }
    }

    /// Runs the PAC file (named, or found on the network). None when there's no answer.
    unsafe fn auto_proxy(url: &str, detect: bool, pac_url: Option<&str>) -> Option<Vec<Route>> {
        let agent = wide("PlanDeck");
        let session = WinHttpOpen(agent.as_ptr(), ACCESS_TYPE_NO_PROXY, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() {
            return None;
        }
        let ms = LOOKUP_TIMEOUT.as_millis() as i32;
        WinHttpSetTimeouts(session, ms, ms, ms, ms);
        let pac = pac_url.map(wide);
        let mut opts = AutoProxyOptions {
            flags: if pac.is_some() { AUTOPROXY_CONFIG_URL } else { 0 } | if detect { AUTOPROXY_AUTO_DETECT } else { 0 },
            auto_detect_flags: if detect { AUTO_DETECT_TYPE_DHCP | AUTO_DETECT_TYPE_DNS_A } else { 0 },
            auto_config_url: pac.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
            reserved: std::ptr::null_mut(),
            reserved2: 0,
            auto_logon_if_challenged: 1,
        };
        let mut info = ProxyInfo { access_type: 0, proxy: std::ptr::null_mut(), proxy_bypass: std::ptr::null_mut() };
        let target = wide(url);
        let ok = WinHttpGetProxyForUrl(session, target.as_ptr(), &mut opts, &mut info) != 0;
        WinHttpCloseHandle(session);
        if !ok {
            return None;
        }
        let list = take(info.proxy);
        let _ = take(info.proxy_bypass);
        let (_, scheme) = host_and_scheme(url);
        Some(match (info.access_type, list) {
            (ACCESS_TYPE_NAMED_PROXY, Some(list)) => parse_windows_list(&list, scheme),
            _ => vec![Route::Direct],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_addresses() {
        assert_eq!(proxy_address("127.0.0.1:54450").as_deref(), Some("http://127.0.0.1:54450"));
        assert_eq!(proxy_address("http://proxy.corp:8080/").as_deref(), Some("http://proxy.corp:8080"));
        assert_eq!(proxy_address("proxy.corp").as_deref(), Some("http://proxy.corp:80"));
        assert_eq!(proxy_address("[::1]:3128").as_deref(), Some("http://[::1]:3128"));
        assert_eq!(proxy_address("socks5://h:1"), None);
        assert_eq!(proxy_address("h:notaport"), None);
        assert_eq!(proxy_address(""), None);
    }

    #[test]
    fn windows_lists() {
        let p = |s: &str| Route::Proxy(s.to_string());
        assert_eq!(parse_windows_list("proxy:8080", "https"), vec![p("http://proxy:8080")]);
        assert_eq!(
            parse_windows_list("http=a:1;https=b:2;socks=c:3", "https"),
            vec![p("http://b:2")]
        );
        assert_eq!(parse_windows_list("a:1; b:2", "http"), vec![p("http://a:1"), p("http://b:2")]);
        assert!(parse_windows_list("socks=c:3", "https").is_empty());
    }

    #[test]
    fn windows_bypass_lists() {
        assert!(windows_bypass("<local>", "intranet"));
        assert!(!windows_bypass("<local>", "github.com"));
        assert!(windows_bypass("*.corp.example;10.*", "build.corp.example"));
        assert!(windows_bypass("*.corp.example;10.*", "10.1.2.3"));
        assert!(!windows_bypass("*.corp.example;10.*", "github.com"));
        assert!(windows_bypass("GitHub.com", "github.com"));
    }

    #[test]
    fn hosts_and_schemes() {
        assert_eq!(host_and_scheme("https://Example.com:8443/x?y"), ("example.com".to_string(), "https"));
        assert_eq!(host_and_scheme("http://u:p@[::1]:80/"), ("::1".to_string(), "http"));
    }

    #[test]
    fn always_ends_direct() {
        assert_eq!(routes("https://github.com/").last(), Some(&Route::Direct));
    }
}
