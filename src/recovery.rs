use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::export_verify::{promote_temp_file, temp_sibling_path};
use crate::project::{load_project, ProjectFile};

pub const RECOVERY_SCHEMA_VERSION: u32 = 1;
static DOC_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Returns a unique, non-colliding document identity for a new or untitled session.
pub fn new_doc_id() -> String {
    let pid = std::process::id();
    let nanos = now_epoch_nanos();
    let seq = DOC_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("doc-{pid}-{nanos}-{seq}")
}

/// Computes a deterministic, collision-resistant recovery identity from a canonical project path
/// (distinguishing `Folder-A/story.cartoon.json` from `Folder-B/story.cartoon.json`, Unicode paths, and spaces).
pub fn doc_id_for_path(path: &Path) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let norm = abs.to_string_lossy().replace('\\', "/").to_lowercase();
    // 64-bit FNV-1a hash + readable sanitized stem
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in norm.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let stem: String = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("project")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect();
    let label = if stem.is_empty() { "project" } else { &stem };
    format!("proj-{label}-{hash:016x}")
}

/// Returns the platform-appropriate app-data recovery directory outside the Git repository.
pub fn default_recovery_dir() -> PathBuf {
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("CartoonStudio").join("recovery");
        }
    }
    #[cfg(not(windows))]
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("cartoon-studio")
                .join("recovery");
        }
    }
    std::env::temp_dir().join("CartoonStudio").join("recovery")
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_epoch_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Metadata stored alongside each atomic recovery snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryMeta {
    pub version: u32,
    pub doc_id: String,
    pub original_path: Option<String>,
    pub display_name: String,
    pub timestamp_epoch_secs: u64,
    pub saved_state_id: u64,
    pub current_state_id: u64,
    pub snapshot_file: String,
    pub owner_pid: u32,
}

#[derive(Debug, Clone)]
pub struct RecoveryCandidate {
    pub meta: RecoveryMeta,
    #[allow(dead_code)]
    pub meta_path: PathBuf,
    pub snapshot_path: PathBuf,
    pub status: String,
    pub original_exists: bool,
    pub original_is_newer: bool,
}

/// Atomically writes a recovery snapshot + metadata record inside `recovery_dir`.
/// Never touches any existing valid snapshot if writing or validation fails.
pub fn write_recovery_snapshot(
    recovery_dir: &Path,
    doc_id: &str,
    original_path: Option<&Path>,
    display_name: &str,
    saved_state_id: u64,
    current_state_id: u64,
    project: &ProjectFile,
) -> Result<PathBuf, String> {
    fs::create_dir_all(recovery_dir).map_err(|e| {
        format!(
            "Could not create recovery dir {}: {e}",
            recovery_dir.display()
        )
    })?;

    let snap_name = format!("{doc_id}.snapshot.json");
    let snap_path = recovery_dir.join(&snap_name);
    let meta_path = recovery_dir.join(format!("{doc_id}.meta.json"));

    let json = project.to_json_pretty()?;
    let snap_tmp = temp_sibling_path(&snap_path, "rsnap");
    {
        let mut f = fs::File::create(&snap_tmp)
            .map_err(|e| format!("Could not create recovery snapshot temp: {e}"))?;
        if let Err(e) = f.write_all(json.as_bytes()).and_then(|()| f.sync_all()) {
            let _ = fs::remove_file(&snap_tmp);
            return Err(format!("Failed writing recovery snapshot: {e}"));
        }
    }
    if let Err(e) = load_project(&snap_tmp) {
        let _ = fs::remove_file(&snap_tmp);
        return Err(format!("Recovery snapshot failed validation: {e}"));
    }
    if let Err(e) = promote_temp_file(&snap_tmp, &snap_path) {
        let _ = fs::remove_file(&snap_tmp);
        return Err(format!("Failed promoting recovery snapshot: {e}"));
    }

    let meta = RecoveryMeta {
        version: RECOVERY_SCHEMA_VERSION,
        doc_id: doc_id.to_string(),
        original_path: original_path.map(|p| p.to_string_lossy().to_string()),
        display_name: display_name.to_string(),
        timestamp_epoch_secs: now_epoch_secs(),
        saved_state_id,
        current_state_id,
        snapshot_file: snap_name,
        owner_pid: std::process::id(),
    };
    let meta_json = serde_json::to_string_pretty(&meta)
        .map_err(|e| format!("Failed serializing recovery metadata: {e}"))?;
    let meta_tmp = temp_sibling_path(&meta_path, "rmeta");
    {
        let mut f = fs::File::create(&meta_tmp)
            .map_err(|e| format!("Could not create recovery metadata temp: {e}"))?;
        if let Err(e) = f
            .write_all(meta_json.as_bytes())
            .and_then(|()| f.sync_all())
        {
            let _ = fs::remove_file(&meta_tmp);
            return Err(format!("Failed writing recovery metadata: {e}"));
        }
    }
    if let Err(e) = promote_temp_file(&meta_tmp, &meta_path) {
        let _ = fs::remove_file(&meta_tmp);
        return Err(format!("Failed promoting recovery metadata: {e}"));
    }

    Ok(snap_path)
}

/// A separate lock survives snapshot replacement. The OS releases it on crash.
#[derive(Debug)]
pub struct Lease {
    file: fs::File,
    path: PathBuf,
}
impl Lease {
    pub fn claim(dir: &Path, id: &str) -> Result<Self, String> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Invalid recovery identity".into());
        }
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{id}.lock"));
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| e.to_string())?;
        file.try_lock()
            .map_err(|e| format!("Recovery already in use: {e}"))?;
        Ok(Self { file, path })
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        // IDs are per session. Keep an abandoned snapshot's lock for discovery.
        if !self.path.with_extension("meta.json").exists() {
            let _ = fs::remove_file(&self.path);
        }
        let _ = self.file.unlock();
    }
}

/// Removes recovery snapshot & metadata for a document (called after explicit save or discard).
pub fn clear_recovery(recovery_dir: &Path, doc_id: &str) {
    let snap = recovery_dir.join(format!("{doc_id}.snapshot.json"));
    let meta = recovery_dir.join(format!("{doc_id}.meta.json"));
    let _ = fs::remove_file(&snap);
    let _ = fs::remove_file(&meta);
}

/// Discovers valid abandoned recovery candidates inside `recovery_dir`, ignoring corrupt records
/// safely and skipping sessions belonging to `current_pid`.
pub fn discover_recoveries(
    recovery_dir: &Path,
    current_pid: u32,
) -> (Vec<RecoveryCandidate>, Vec<String>) {
    let mut found = Vec::new();
    let mut warnings = Vec::new();
    let Ok(rd) = fs::read_dir(recovery_dir) else {
        return (found, warnings);
    };

    for entry in rd.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if !name.ends_with(".meta.json") {
            continue;
        }
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                warnings.push(format!(
                    "Skipped unreadable recovery metadata '{name}': {e}"
                ));
                continue;
            }
        };
        let meta: RecoveryMeta =
            match serde_json::from_str(text.strip_prefix('\u{FEFF}').unwrap_or(&text)) {
                Ok(m) => m,
                Err(e) => {
                    warnings.push(format!("Skipped corrupt recovery metadata '{name}': {e}"));
                    continue;
                }
            };
        if meta.version == 0 || meta.version > RECOVERY_SCHEMA_VERSION {
            warnings.push(format!(
                "Skipped unsupported recovery schema v{} in '{name}'.",
                meta.version
            ));
            continue;
        }
        if meta.owner_pid == current_pid {
            continue;
        }

        if name != format!("{}.meta.json", meta.doc_id)
            || meta.snapshot_file != format!("{}.snapshot.json", meta.doc_id)
        {
            warnings.push(format!("Inconsistent recovery files for {name}"));
            continue;
        }
        let Ok(_lease) = Lease::claim(recovery_dir, &meta.doc_id) else {
            continue;
        };
        let snap_path = recovery_dir.join(&meta.snapshot_file);
        if !snap_path.is_file() {
            warnings.push(format!(
                "Skipped recovery '{name}': snapshot '{}' missing.",
                meta.snapshot_file
            ));
            continue;
        }
        if let Err(e) = load_project(&snap_path) {
            warnings.push(format!(
                "Skipped corrupt recovery snapshot '{}': {e}",
                meta.snapshot_file
            ));
            continue;
        }

        let (original_exists, original_is_newer) = match meta.original_path.as_deref() {
            Some(orig) if !orig.trim().is_empty() => {
                let op = Path::new(orig);
                if op.is_file() {
                    let orig_mtime = fs::metadata(op)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    (
                        true,
                        orig_mtime > meta.timestamp_epoch_secs.saturating_add(1),
                    )
                } else {
                    (false, false)
                }
            }
            _ => (false, false),
        };

        let status = if original_is_newer {
            "Older than saved file".into()
        } else if meta.original_path.is_none() {
            "Untitled unsaved session".into()
        } else if !original_exists {
            "Original file missing".into()
        } else {
            "Unsaved changes available".into()
        };

        found.push(RecoveryCandidate {
            meta,
            meta_path: path,
            snapshot_path: snap_path,
            status,
            original_exists,
            original_is_newer,
        });
    }

    found.sort_by(|a, b| {
        b.meta
            .timestamp_epoch_secs
            .cmp(&a.meta.timestamp_epoch_secs)
    });
    (found, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::AnimationClip;
    use crate::model::demo_scene;

    #[test]
    fn recovery_isolates_untitled_and_identical_filename_projects_and_skips_corrupt() {
        let dir = std::env::temp_dir().join("cm_multi_recovery_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rec_dir = dir.join("recovery");

        // 1. Two independent untitled projects never collide
        let u1 = new_doc_id();
        let u2 = new_doc_id();
        assert_ne!(u1, u2);
        let mut s1 = demo_scene();
        s1.name = "Untitled One".into();
        let mut s2 = demo_scene();
        s2.name = "Untitled Two".into();
        write_recovery_snapshot(
            &rec_dir,
            &u1,
            None,
            "Untitled 1",
            1,
            4,
            &ProjectFile::new(s1, AnimationClip::new("U1", 2.0)),
        )
        .unwrap();
        write_recovery_snapshot(
            &rec_dir,
            &u2,
            None,
            "Untitled 2",
            1,
            7,
            &ProjectFile::new(s2, AnimationClip::new("U2", 3.0)),
        )
        .unwrap();

        // 2. Identical filenames in different folders get completely separate recovery IDs
        let fa = dir.join("Folder-A").join("story.cartoon.json");
        let fb = dir.join("Folder-B").join("story.cartoon.json");
        fs::create_dir_all(fa.parent().unwrap()).unwrap();
        fs::create_dir_all(fb.parent().unwrap()).unwrap();
        let ida = doc_id_for_path(&fa);
        let idb = doc_id_for_path(&fb);
        assert_ne!(ida, idb);

        let mut sa = demo_scene();
        sa.name = "Folder A Story".into();
        let mut sb = demo_scene();
        sb.name = "Folder B Story".into();
        write_recovery_snapshot(
            &rec_dir,
            &ida,
            Some(&fa),
            "story (A)",
            1,
            2,
            &ProjectFile::new(sa, AnimationClip::new("A", 1.0)),
        )
        .unwrap();
        write_recovery_snapshot(
            &rec_dir,
            &idb,
            Some(&fb),
            "story (B)",
            1,
            3,
            &ProjectFile::new(sb, AnimationClip::new("B", 1.0)),
        )
        .unwrap();

        // 3. Corrupt recovery JSON is safely skipped with warning
        fs::write(rec_dir.join("broken.meta.json"), "{corrupt").unwrap();

        // Pretend current process is a restarted new PID (not equal to writer PID)
        let (found, warnings) = discover_recoveries(&rec_dir, std::process::id().wrapping_add(999));
        assert_eq!(found.len(), 4);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("corrupt"));

        // Clear only u1 -> other 3 remain untouched!
        clear_recovery(&rec_dir, &u1);
        let (after, _) = discover_recoveries(&rec_dir, std::process::id().wrapping_add(999));
        assert_eq!(after.len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }
}
