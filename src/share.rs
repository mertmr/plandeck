//! Share links: plan JSON compressed with deflate and encoded as base64url in `#plan=...`.

use crate::model::Project;

pub const WEB_APP: &str = "https://mertmr.github.io/plandeck/";
const KEY: &str = "plan=";
pub const LONG_LINK: usize = 8000;
const MAX_PLAN_BYTES: usize = 64 << 20;
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn web_base() -> String {
    #[cfg(target_arch = "wasm32")]
    if let Some(a) = crate::storage::page_address() { return a; }
    WEB_APP.to_string()
}

pub(crate) fn encode_json(json: &[u8], base: &str) -> String {
    let packed = miniz_oxide::deflate::compress_to_vec(json, 9);
    format!("{}#{KEY}{}", base.split('#').next().unwrap_or(base), b64url_encode(&packed))
}

pub fn link(p: &Project, base: &str) -> Result<String, String> {
    Ok(encode_json(&serde_json::to_vec(p).map_err(|e| e.to_string())?, base))
}

pub fn is_share_link(s: &str) -> bool { payload(s).is_some() }

pub fn open(s: &str) -> Result<Project, String> {
    const CUT: &str = "This link doesn't hold a plan PlanDeck can read. It may have been cut off when it was sent; ask for the link again, or for the .plandeck file.";
    let packed = b64url_decode(payload(s).ok_or("This isn't a PlanDeck share link.")?).ok_or(CUT)?;
    let json = miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, MAX_PLAN_BYTES).map_err(|_| CUT)?;
    Project::from_json_bytes(&json).map_err(|_| CUT.into())
}

fn payload(s: &str) -> Option<&str> {
    let frag = s.trim().split_once('#').map_or(s.trim(), |(_, f)| f);
    frag.split('&').find_map(|p| p.strip_prefix(KEY)).filter(|d| !d.is_empty())
}

fn b64url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..chunk.len() + 1 { out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char); }
    }
    out
}

fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62, b'_' | b'/' => 63, b'=' => break, _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; out.push((acc >> bits) as u8); acc &= (1 << bits) - 1; }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Project { Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap()) }

    #[test]
    fn base64_round_trips() {
        for n in 0..70 {
            let bytes: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            let s = b64url_encode(&bytes);
            assert!(!s.contains(['+', '/', '=']) && b64url_decode(&s).unwrap() == bytes, "length {n}");
        }
        assert_eq!(b64url_encode(b"hello"), "aGVsbG8");
    }

    #[test]
    fn a_plan_survives_the_link() {
        let mut p = sample();
        p.schedule();
        let url = link(&p, WEB_APP).unwrap();
        assert!(url.starts_with("https://mertmr.github.io/plandeck/#plan=") && url.len() < LONG_LINK && is_share_link(&url));
        let mut back = open(&url).unwrap();
        back.schedule();
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&p).unwrap());
        assert_eq!(open(&url[url.find('#').unwrap()..]).unwrap().tasks.len(), p.tasks.len());
    }

    #[test]
    fn a_new_link_replaces_an_old_fragment() {
        let url = link(&sample(), "http://127.0.0.1:8080/#plan=old").unwrap();
        assert!(url.matches('#').count() == 1 && url.starts_with("http://127.0.0.1:8080/#plan="));
    }

    #[test]
    fn broken_links_are_refused_kindly() {
        let url = link(&sample(), WEB_APP).unwrap();
        assert!(open(&url[..url.len() / 2]).unwrap_err().contains("cut off"));
        assert!(open("https://mertmr.github.io/plandeck/#plan=!!!").is_err());
        assert!(!is_share_link("https://mertmr.github.io/plandeck/") && !is_share_link("#plan="));
        assert!(open("https://example.com/").unwrap_err().contains("isn't a PlanDeck share link"));
    }
}
