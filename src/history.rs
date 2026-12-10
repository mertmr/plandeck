//! Time machine: keeps versioned copies of a plan next to settings, merging unnamed saves within 10 min.

use crate::model::Project;
use chrono::{Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MERGE_MINUTES: i64 = 10;
const MAX_VERSIONS: usize = 300;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Version {
    pub id: String,
    pub saved: NaiveDateTime,
    #[serde(default)] pub label: String,
    pub tasks: usize,
    pub done: usize,
    pub finish: Option<NaiveDateTime>,
    #[serde(default)] pub headline: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Index { file: String, versions: Vec<Version> }

fn root() -> Option<PathBuf> { std::env::var_os("PLANDECK_DATA_DIR").map(PathBuf::from).or_else(|| crate::app::prefs_path().and_then(|p| p.parent().map(Path::to_path_buf))).map(|d| d.join("history")) }
fn read_index(dir: &Path) -> Index { std::fs::read_to_string(dir.join("index.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default() }

pub fn dir_for(file: &Path) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let abs = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let key: String = Sha256::digest(abs.to_string_lossy().as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    let stem: String = file.file_stem().map(|s| crate::app::sanitize(&s.to_string_lossy())).unwrap_or_default().chars().take(40).collect();
    Some(root()?.join(format!("{stem}-{key}")))
}

fn write_index(dir: &Path, ix: &Index) -> Result<(), String> {
    let tmp = dir.join("index.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(ix).map_err(|e| e.to_string())?).and_then(|_| std::fs::rename(&tmp, dir.join("index.json"))).map_err(|e| e.to_string())
}

pub fn list(file: &Path) -> Vec<Version> { dir_for(file).map(|d| read_index(&d).versions).unwrap_or_default() }
pub fn recent(file: &Path, n: usize) -> Vec<Project> { list(file).iter().rev().take(n).filter_map(|v| load(file, &v.id).ok()).collect() }
pub fn version_before(file: &Path, at: NaiveDateTime) -> Option<Version> { list(file).into_iter().rev().find(|v| v.saved <= at) }

pub fn load(file: &Path, id: &str) -> Result<Project, String> {
    let dir = dir_for(file).ok_or("No history folder")?;
    let s = std::fs::read_to_string(dir.join(format!("{id}.plandeck"))).map_err(|e| format!("Couldn't read that version: {e}"))?;
    let mut p: Project = serde_json::from_str(&s).map_err(|e| format!("That version is damaged: {e}"))?;
    p.normalize_levels(); p.after_load(); p.schedule();
    Ok(p)
}

pub fn record(file: &Path, p: &Project) -> Result<Option<Version>, String> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    record_at(file, p, Local::now().naive_local())
}

pub fn record_at(file: &Path, p: &Project, now: NaiveDateTime) -> Result<Option<Version>, String> {
    let dir = dir_for(file).ok_or("No place to keep versions")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut ix = read_index(&dir); ix.file = file.to_string_lossy().to_string();
    let json = serde_json::to_string(p).map_err(|e| e.to_string())?;
    let mut gone = vec![];
    if let Some(l) = ix.versions.last().cloned() {
        if std::fs::read_to_string(dir.join(format!("{}.plandeck", l.id))).ok().as_deref() == Some(json.as_str()) { return Ok(None); }
        if l.label.is_empty() && (now - l.saved).num_minutes() < MERGE_MINUTES { ix.versions.pop(); gone.push(l.id); }
    }
    let before = ix.versions.last().and_then(|prev| load(file, &prev.id).ok());
    let mut id = now.format("%Y%m%d-%H%M%S").to_string();
    while ix.versions.iter().any(|v| v.id == id) || gone.contains(&id) { id.push('b'); }
    std::fs::write(dir.join(format!("{id}.plandeck")), &json).map_err(|e| e.to_string())?;
    let mut sched = p.clone(); sched.schedule();
    let headline = before.as_ref().map_or_else(|| "First kept version".into(), |b| crate::diff::compare(b, &sched).headline());
    let leaves = sched.tasks.iter().filter(|t| !t.summary);
    let v = Version {
        id, saved: now, label: String::new(), headline, tasks: leaves.clone().count(),
        done: leaves.filter(|t| t.percent >= 100).count(), finish: (!sched.tasks.is_empty()).then(|| sched.finish_date()),
    };
    ix.versions.push(v.clone());
    while ix.versions.len() > MAX_VERSIONS { let Some(k) = ix.versions.iter().position(|v| v.label.is_empty()) else { break }; gone.push(ix.versions.remove(k).id); }
    write_index(&dir, &ix)?;
    for g in gone { let _ = std::fs::remove_file(dir.join(format!("{g}.plandeck"))); }
    Ok(Some(v))
}

pub fn set_label(file: &Path, id: &str, label: &str) -> Result<(), String> {
    let dir = dir_for(file).ok_or("No history folder")?;
    let mut ix = read_index(&dir);
    ix.versions.iter_mut().find(|v| v.id == id).ok_or("That version is gone")?.label = label.trim().to_string();
    write_index(&dir, &ix)
}

#[cfg(test)] pub static TEST_DATA_DIR: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, NaiveDate};

    fn with_fixture(name: &str, f: impl FnOnce(&Path, Project, NaiveDateTime)) {
        let _lock = TEST_DATA_DIR.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("plandeck-history-{name}-{}", std::process::id()));
        std::env::set_var("PLANDECK_DATA_DIR", &tmp);
        let d = NaiveDate::from_ymd_opt(2026, 3, 2).unwrap();
        let mut p = Project::sample(d); p.schedule();
        f(&tmp.join("Plan.mpp"), p, d.and_hms_opt(9, 0, 0).unwrap());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn versions_are_kept_merged_and_named() {
        with_fixture("test", |file, mut p, t0| {
            let min = Duration::minutes;
            assert!(record_at(file, &p, t0).unwrap().is_some());
            assert!(record_at(file, &p, t0 + min(1)).unwrap().is_none());
            p.tasks[1].name = "Changed".into();
            record_at(file, &p, t0 + min(3)).unwrap();
            assert_eq!(list(file).len(), 1);
            set_label(file, &list(file)[0].id, "Sent to client").unwrap();
            p.tasks[2].name = "Changed again".into();
            record_at(file, &p, t0 + min(5)).unwrap();
            let vs = list(file);
            assert_eq!((vs.len(), vs[0].label.as_str()), (2, "Sent to client"));
            assert!(vs[1].headline.contains("1 task changed"), "{}", vs[1].headline);
            assert_eq!(load(file, &vs[0].id).unwrap().tasks[1].name, "Changed");
            assert_eq!(version_before(file, t0 + min(4)).unwrap().id, vs[0].id);
        });
    }

    #[test]
    fn a_failed_save_keeps_the_version_it_would_replace() {
        with_fixture("fail-test", |file, mut p, t0| {
            record_at(file, &p, t0).unwrap();
            let t1 = t0 + Duration::minutes(3);
            std::fs::create_dir_all(dir_for(file).unwrap().join(format!("{}.plandeck", t1.format("%Y%m%d-%H%M%S")))).unwrap();
            p.tasks[1].name = "Changed".into();
            assert!(record_at(file, &p, t1).is_err());
            let vs = list(file);
            assert_eq!(vs.len(), 1);
            assert!(load(file, &vs[0].id).is_ok());
        });
    }
}
