//! Opening and saving project files in all supported formats.

use crate::model::Project;
use std::path::Path;

pub const NATIVE_EXT: &str = "plandeck";

pub fn open_any(path: &Path) -> Result<Project, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Project".into());
    if bytes.len() >= 8 && bytes[..8] == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] {
        return crate::mpp::read_mpp(path);
    }
    let text = decode_text(&bytes);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('{') {
        let mut p: Project = serde_json::from_str(trimmed).map_err(|e| format!("This project file is damaged: {e}"))?;
        p.normalize_levels();
        p.schedule();
        return Ok(p);
    }
    if trimmed.starts_with('<') {
        return crate::xmlio::read_mspdi(trimmed, &stem);
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "mpp" {
        return Err("This .mpp file isn't in a format that can be read (it may be encrypted or damaged).".into());
    }
    Err("This file type isn't supported. Open .mpp, project .xml or .plandeck files.".into())
}

/// File text as UTF-8 or UTF-16 (Project XML can be saved either way).
fn decode_text(b: &[u8]) -> String {
    let utf16 = |big: bool, body: &[u8]| {
        let units: Vec<u16> = body.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    match b {
        [0xFF, 0xFE, rest @ ..] => utf16(false, rest),
        [0xFE, 0xFF, rest @ ..] => utf16(true, rest),
        [b'<', 0, ..] => utf16(false, b),
        [0, b'<', ..] => utf16(true, b),
        _ => String::from_utf8_lossy(b).to_string(),
    }
}

pub fn save_native(p: &Project, path: &Path) -> Result<(), String> {
    let s = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    std::fs::write(path, s).map_err(|e| format!("Couldn't save: {e}"))
}

pub fn save_xml(p: &Project, path: &Path) -> Result<(), String> {
    std::fs::write(path, crate::xmlio::write_mspdi(p)).map_err(|e| format!("Couldn't save: {e}"))
}

pub fn save_csv(p: &Project, path: &Path) -> Result<(), String> {
    std::fs::write(path, crate::xmlio::write_csv(p)).map_err(|e| format!("Couldn't save: {e}"))
}

/// Text dump used for checking imports from the command line.
pub fn dump(p: &Project) -> String {
    let mut s = format!("Project: {} (start {}, source {})\n", p.name, p.start, p.source);
    for (i, t) in p.tasks.iter().enumerate() {
        s.push_str(&format!(
            "{:>3} uid={:<4} L{} {:<40} {:>10} {} -> {} pct={} preds=[{}] res=[{}]{}\n",
            i + 1,
            t.uid,
            t.level,
            format!("{}{}", "  ".repeat(t.level as usize - 1), t.name),
            crate::model::fmt_duration(t.duration),
            t.start.format("%Y-%m-%d %H:%M"),
            t.finish.format("%Y-%m-%d %H:%M"),
            t.percent,
            p.pred_text(t),
            p.resource_names(t),
            if t.summary { " [summary]" } else { "" }
        ));
    }
    for (k, f) in p.custom_fields.iter().enumerate() {
        let vals: Vec<String> = p.tasks.iter().enumerate().map(|(i, _)| p.custom_value(i, k).to_string()).filter(|v| !v.is_empty()).collect();
        s.push_str(&format!("Custom field {} ({}): {}\n", f.name, f.field, vals.join(" | ")));
    }
    for r in &p.resources {
        s.push_str(&format!("Resource {} {} ({}) group={}\n", r.uid, r.name, r.initials, r.group));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_and_xml_roundtrip() {
        let p = Project::sample(chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        let dir = std::env::temp_dir();
        let a = dir.join("plandeck_rt.plandeck");
        let b = dir.join("plandeck_rt.xml");
        save_native(&p, &a).unwrap();
        save_xml(&p, &b).unwrap();
        let pa = open_any(&a).unwrap();
        let pb = open_any(&b).unwrap();
        let body = |s: String| s.lines().skip(1).map(|l| l.to_string()).collect::<Vec<_>>();
        assert_eq!(body(dump(&p)), body(dump(&pa)));
        assert_eq!(body(dump(&p)), body(dump(&pb)));
    }
}

#[cfg(test)]
mod decode_tests {
    #[test]
    fn utf16_project_xml() {
        let text = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><Project><Title>Ç</Title></Project>";
        let mut b = vec![0xFF, 0xFE];
        b.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
        assert_eq!(super::decode_text(&b), text);
    }
}
