//! Share links: the whole plan packed into a link to the browser version, so whoever opens it
//! sees the plan without installing anything or downloading a file.
//!
//! The plan travels in the part of the address after `#` (`…/plandeck/#plan=…`), which the
//! browser never sends to the server: the page reads it, nothing is uploaded or kept anywhere.
//! It is the `.plandeck` file (JSON), compressed with deflate and written as base64url.
//! A future format would use a different key than `plan=`, so older links keep opening.

use crate::model::Project;

/// The browser version, where links made in the desktop app open.
pub const WEB_APP: &str = "https://mertmr.github.io/plandeck/";

/// The key in the address's `#` part that holds the plan.
const KEY: &str = "plan=";

/// Past this many characters a link may be cut off by chat apps and email programs.
pub const LONG_LINK: usize = 8000;

/// A decompressed plan bigger than this is refused (a damaged or hostile link).
const MAX_PLAN_BYTES: usize = 64 << 20;

/// Where links made here open: the page this is running in (so a copy served elsewhere, or
/// locally while developing, makes links to itself), or the published browser version.
pub fn web_base() -> String {
    #[cfg(target_arch = "wasm32")]
    if let Some(a) = crate::storage::page_address() {
        return a;
    }
    WEB_APP.to_string()
}

/// A link to `base` (the browser version's address) that opens a copy of `p`.
pub fn link(p: &Project, base: &str) -> Result<String, String> {
    let json = serde_json::to_vec(p).map_err(|e| e.to_string())?;
    let packed = miniz_oxide::deflate::compress_to_vec(&json, 9);
    let base = base.split('#').next().unwrap_or(base);
    Ok(format!("{base}#{KEY}{}", b64url_encode(&packed)))
}

/// Whether a link or the `#` part of an address holds a shared plan.
pub fn is_share_link(s: &str) -> bool {
    payload(s).is_some()
}

/// The plan in a share link (the whole link, or just its `#` part).
pub fn open(s: &str) -> Result<Project, String> {
    const CUT: &str = "This link doesn't hold a plan PlanDeck can read. It may have been cut off when it was sent; ask for the link again, or for the .plandeck file.";
    let data = payload(s).ok_or("This isn't a PlanDeck share link.")?;
    let packed = b64url_decode(data).ok_or(CUT)?;
    let json = miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, MAX_PLAN_BYTES).map_err(|_| CUT)?;
    let mut p: Project = serde_json::from_slice(&json).map_err(|_| CUT)?;
    p.normalize_levels();
    p.after_load();
    Ok(p)
}

/// The encoded plan after `#plan=`.
fn payload(s: &str) -> Option<&str> {
    let frag = s.trim().split_once('#').map(|(_, f)| f).unwrap_or(s.trim());
    // other `&key=value` parts are ignored, so a link can carry more later
    frag.split('&').find_map(|part| part.strip_prefix(KEY)).filter(|d| !d.is_empty())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 with the URL-safe alphabet and no padding.
fn b64url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..chunk.len() + 1 {
            out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// Reads URL-safe base64; also accepts the standard alphabet and padding, in case a link was
/// retyped or passed through something that "fixed" it.
fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        for n in 0..70 {
            let bytes: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            let s = b64url_encode(&bytes);
            assert!(!s.contains(['+', '/', '=']));
            assert_eq!(b64url_decode(&s).unwrap(), bytes, "length {n}");
        }
        assert_eq!(b64url_encode(b"hello"), "aGVsbG8");
    }

    #[test]
    fn a_plan_survives_the_link() {
        let mut p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let url = link(&p, WEB_APP).unwrap();
        assert!(url.starts_with("https://mertmr.github.io/plandeck/#plan="));
        // the sample plan fits comfortably in a chat message
        assert!(url.len() < LONG_LINK, "{} characters", url.len());
        assert!(is_share_link(&url));
        let mut back = open(&url).unwrap();
        back.schedule();
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&p).unwrap());
        // the `#` part alone (as the page reads it) opens too
        let frag = &url[url.find('#').unwrap()..];
        assert_eq!(open(frag).unwrap().tasks.len(), p.tasks.len());
    }

    #[test]
    fn a_new_link_replaces_an_old_fragment() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        let url = link(&p, "http://127.0.0.1:8080/#plan=old").unwrap();
        assert_eq!(url.matches('#').count(), 1);
        assert!(url.starts_with("http://127.0.0.1:8080/#plan="));
    }

    #[test]
    fn broken_links_are_refused_kindly() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        let url = link(&p, WEB_APP).unwrap();
        // cut off in transit
        assert!(open(&url[..url.len() / 2]).unwrap_err().contains("cut off"));
        assert!(open("https://mertmr.github.io/plandeck/#plan=!!!").is_err());
        assert!(!is_share_link("https://mertmr.github.io/plandeck/"));
        assert!(!is_share_link("#plan="));
        assert!(open("https://example.com/").unwrap_err().contains("isn't a PlanDeck share link"));
    }
}
