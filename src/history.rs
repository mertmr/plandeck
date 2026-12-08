//! The time machine: a copy of the plan is kept each time it's saved, so any earlier version
//! can be looked at, compared with now, restored or used as the baseline.
//!
//! Versions are kept next to the settings (not next to the project file, which stays exactly
//! as Microsoft Project expects it), in a folder per project file. Saves less than ten minutes
//! apart are kept as one version, unless the earlier one was given a name.

use crate::model::Project;
use chrono::{Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Saves closer together than this (in minutes) are kept as one version.
const MERGE_MINUTES: i64 = 10;
/// The most versions kept for one file (named versions are always kept).
const MAX_VERSIONS: usize = 300;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Version {
    /// File name of the copy in the history folder (without extension).
    pub id: String,
    pub saved: NaiveDateTime,
    /// A name given to this version ("Sent to the client"); named versions are always kept.
    #[serde(default)]
    pub label: String,
    pub tasks: usize,
    pub done: usize,
    pub finish: Option<NaiveDateTime>,
    /// What changed since the version before, in a line.
    #[serde(default)]
    pub headline: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    /// The project file these versions belong to.
    file: String,
    versions: Vec<Version>,
}

/// Where all history folders live (`PLANDECK_DATA_DIR` overrides it, e.g. for tests).
fn root() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("PLANDECK_DATA_DIR") {
        return Some(PathBuf::from(d).join("history"));
    }
    crate::app::prefs_path().and_then(|p| p.parent().map(|d| d.join("history")))
}

/// The history folder of one project file.
pub fn dir_for(file: &Path) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let abs = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let h = Sha256::digest(abs.to_string_lossy().as_bytes());
    let key: String = h.iter().take(8).map(|b| format!("{b:02x}")).collect();
    let stem = file
        .file_stem()
        .map(|s| crate::app::sanitize(&s.to_string_lossy()))
        .unwrap_or_default();
    let stem: String = stem.chars().take(40).collect();
    Some(root()?.join(format!("{stem}-{key}")))
}

fn read_index(dir: &Path) -> Index {
    std::fs::read_to_string(dir.join("index.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_index(dir: &Path, ix: &Index) -> Result<(), String> {
    let s = serde_json::to_string_pretty(ix).map_err(|e| e.to_string())?;
    let tmp = dir.join("index.json.tmp");
    std::fs::write(&tmp, s)
        .and_then(|_| std::fs::rename(&tmp, dir.join("index.json")))
        .map_err(|e| e.to_string())
}

/// The kept versions of a file, oldest first.
pub fn list(file: &Path) -> Vec<Version> {
    dir_for(file)
        .map(|d| read_index(&d).versions)
        .unwrap_or_default()
}

/// A kept version, scheduled.
pub fn load(file: &Path, id: &str) -> Result<Project, String> {
    let dir = dir_for(file).ok_or("No history folder")?;
    let s = std::fs::read_to_string(dir.join(format!("{id}.plandeck")))
        .map_err(|e| format!("Couldn't read that version: {e}"))?;
    let mut p: Project =
        serde_json::from_str(&s).map_err(|e| format!("That version is damaged: {e}"))?;
    p.normalize_levels();
    p.after_load();
    p.schedule();
    Ok(p)
}

/// The most recent kept versions (up to `n`), newest first, for finding where two copies of
/// the plan split.
pub fn recent(file: &Path, n: usize) -> Vec<Project> {
    list(file)
        .iter()
        .rev()
        .take(n)
        .filter_map(|v| load(file, &v.id).ok())
        .collect()
}

/// Keep a copy of `p`, just saved to `file`. Returns the version kept (None if the plan is the
/// same as the last kept version).
pub fn record(file: &Path, p: &Project) -> Result<Option<Version>, String> {
    // saves are kept from background threads; one at a time
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    record_at(file, p, Local::now().naive_local())
}

pub fn record_at(file: &Path, p: &Project, now: NaiveDateTime) -> Result<Option<Version>, String> {
    let dir = dir_for(file).ok_or("No place to keep versions")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut ix = read_index(&dir);
    ix.file = file.to_string_lossy().to_string();
    let json = serde_json::to_string(p).map_err(|e| e.to_string())?;
    let last = ix.versions.last().cloned();
    let mut before: Option<Project> = None;
    // copies no longer listed, deleted only once the new index is saved (so a failed save
    // never leaves the index pointing at a missing file)
    let mut gone: Vec<String> = vec![];
    if let Some(l) = &last {
        if std::fs::read_to_string(dir.join(format!("{}.plandeck", l.id)))
            .ok()
            .as_deref()
            == Some(json.as_str())
        {
            return Ok(None);
        }
        // a save soon after the last one replaces it (unless that one has a name)
        if l.label.is_empty() && (now - l.saved).num_minutes() < MERGE_MINUTES {
            ix.versions.pop();
            gone.push(l.id.clone());
        }
    }
    if let Some(prev) = ix.versions.last() {
        before = load(file, &prev.id).ok();
    }
    let mut id = now.format("%Y%m%d-%H%M%S").to_string();
    // not the id of the version being replaced either, so its copy is still there if this fails
    while ix.versions.iter().any(|v| v.id == id) || gone.contains(&id) {
        id.push('b');
    }
    std::fs::write(dir.join(format!("{id}.plandeck")), &json).map_err(|e| e.to_string())?;
    let mut sched = p.clone();
    sched.schedule();
    let headline = match &before {
        Some(b) => crate::diff::compare(b, &sched).headline(),
        None => "First kept version".into(),
    };
    let leaves = sched.tasks.iter().filter(|t| !t.summary);
    let v = Version {
        id,
        saved: now,
        label: String::new(),
        tasks: leaves.clone().count(),
        done: leaves.filter(|t| t.percent >= 100).count(),
        finish: if sched.tasks.is_empty() {
            None
        } else {
            Some(sched.finish_date())
        },
        headline,
    };
    ix.versions.push(v.clone());
    // drop the oldest unnamed versions over the limit
    while ix.versions.len() > MAX_VERSIONS {
        let Some(k) = ix.versions.iter().position(|v| v.label.is_empty()) else {
            break;
        };
        gone.push(ix.versions.remove(k).id);
    }
    write_index(&dir, &ix)?;
    for g in gone {
        let _ = std::fs::remove_file(dir.join(format!("{g}.plandeck")));
    }
    Ok(Some(v))
}

/// Give a version a name (an empty name removes it).
pub fn set_label(file: &Path, id: &str, label: &str) -> Result<(), String> {
    let dir = dir_for(file).ok_or("No history folder")?;
    let mut ix = read_index(&dir);
    let v = ix
        .versions
        .iter_mut()
        .find(|v| v.id == id)
        .ok_or("That version is gone")?;
    v.label = label.trim().to_string();
    write_index(&dir, &ix)
}

/// The version kept closest to `days` days ago (at or before it), for "since last week".
pub fn version_before(file: &Path, at: NaiveDateTime) -> Option<Version> {
    list(file).into_iter().rev().find(|v| v.saved <= at)
}

/// Tests that point `PLANDECK_DATA_DIR` somewhere take this first, so they don't run together.
#[cfg(test)]
pub static TEST_DATA_DIR: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, NaiveDate};

    #[test]
    fn versions_are_kept_merged_and_named() {
        let _lock = TEST_DATA_DIR.lock().unwrap_or_else(|e| e.into_inner());
        let tmp =
            std::env::temp_dir().join(format!("plandeck-history-test-{}", std::process::id()));
        std::env::set_var("PLANDECK_DATA_DIR", &tmp);
        let file = tmp.join("Plan.mpp");
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let t0 = NaiveDate::from_ymd_opt(2026, 3, 2)
            .unwrap()
            .and_hms_opt(9, 0, 0)
            .unwrap();
        assert!(record_at(&file, &p, t0).unwrap().is_some());
        // the same plan again isn't kept twice
        assert!(record_at(&file, &p, t0 + Duration::minutes(1))
            .unwrap()
            .is_none());
        // a change soon after replaces the last version
        p.tasks[1].name = "Changed".into();
        record_at(&file, &p, t0 + Duration::minutes(3)).unwrap();
        assert_eq!(list(&file).len(), 1);
        set_label(&file, &list(&file)[0].id, "Sent to client").unwrap();
        // a named version is kept even when the next save is soon after
        p.tasks[2].name = "Changed again".into();
        record_at(&file, &p, t0 + Duration::minutes(5)).unwrap();
        let vs = list(&file);
        assert_eq!(vs.len(), 2);
        assert_eq!(vs[0].label, "Sent to client");
        assert!(
            vs[1].headline.contains("1 task changed"),
            "{}",
            vs[1].headline
        );
        let back = load(&file, &vs[0].id).unwrap();
        assert_eq!(back.tasks[1].name, "Changed");
        assert_eq!(
            version_before(&file, t0 + Duration::minutes(4)).unwrap().id,
            vs[0].id
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_failed_save_keeps_the_version_it_would_replace() {
        let _lock = TEST_DATA_DIR.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir()
            .join(format!("plandeck-history-fail-test-{}", std::process::id()));
        std::env::set_var("PLANDECK_DATA_DIR", &tmp);
        let file = tmp.join("Plan.mpp");
        let mut p = Project::sample(NaiveDate::from_ymd_opt(2026, 3, 2).unwrap());
        p.schedule();
        let t0 = NaiveDate::from_ymd_opt(2026, 3, 2)
            .unwrap()
            .and_hms_opt(9, 0, 0)
            .unwrap();
        record_at(&file, &p, t0).unwrap();
        // a folder where the new copy would go makes writing it fail
        let t1 = t0 + Duration::minutes(3);
        let dir = dir_for(&file).unwrap();
        std::fs::create_dir_all(dir.join(format!("{}.plandeck", t1.format("%Y%m%d-%H%M%S"))))
            .unwrap();
        p.tasks[1].name = "Changed".into();
        assert!(record_at(&file, &p, t1).is_err());
        let vs = list(&file);
        assert_eq!(vs.len(), 1);
        assert!(load(&file, &vs[0].id).is_ok());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
