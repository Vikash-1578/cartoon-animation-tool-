use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::anim::AnimationClip;
use crate::model::Scene;

pub const PROJECT_FORMAT_VERSION: u32 = 1;

/// Complete serializable cartoon project (scene, pose, and single or multi-character animation).
/// Backward compatible with legacy single-clip `.cartoon.json` files (missing `character_clips`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub version: u32,
    pub scene: Scene,
    /// Legacy primary clip (kept for full backwards compatibility with v1 JSON files).
    pub clip: AnimationClip,
    /// Multi-character clips keyed by `character_id`.
    #[serde(default)]
    pub character_clips: BTreeMap<u32, AnimationClip>,
}

impl ProjectFile {
    pub fn new(scene: Scene, clip: AnimationClip) -> Self {
        let mut character_clips = BTreeMap::new();
        if let Some(first) = scene.characters.first() {
            character_clips.insert(first.id, clip.clone());
        }
        Self {
            version: PROJECT_FORMAT_VERSION,
            scene,
            clip,
            character_clips,
        }
    }

    pub fn new_multi(
        scene: Scene,
        character_clips: BTreeMap<u32, AnimationClip>,
        primary_char_id: u32,
        fallback_duration: f32,
    ) -> Self {
        let clip = character_clips
            .get(&primary_char_id)
            .or_else(|| character_clips.values().next())
            .cloned()
            .unwrap_or_else(|| AnimationClip::new("Animation 1", fallback_duration.max(0.5)));
        Self {
            version: PROJECT_FORMAT_VERSION,
            scene,
            clip,
            character_clips,
        }
    }

    /// Resolves effective per-character clips, upgrading legacy single-clip files automatically.
    pub fn resolve_clips(&self) -> BTreeMap<u32, AnimationClip> {
        if !self.character_clips.is_empty() {
            return self.character_clips.clone();
        }
        let mut out = BTreeMap::new();
        if let Some(first) = self.scene.characters.first() {
            out.insert(first.id, self.clip.clone());
        }
        out
    }

    /// Returns the maximum clip duration across all characters (at least 0.5s).
    pub fn max_duration(&self) -> f32 {
        let mut d = self.clip.duration;
        for c in self.character_clips.values() {
            d = d.max(c.duration);
        }
        if d.is_finite() {
            d.max(0.5)
        } else {
            3.0
        }
    }

    /// Ensures loaded data satisfies runtime invariants (valid unique bones, acyclic hierarchy,
    /// finite transforms, joint limits, pinned neck, sorted keyframes).
    pub fn sanitize(&mut self) {
        for ch in &mut self.scene.characters {
            sanitize_character_rig(ch);
            ch.enforce_all_constraints();
        }
        sanitize_clip(&mut self.clip);
        for clip in self.character_clips.values_mut() {
            sanitize_clip(clip);
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("JSON serialize error: {e}"))
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        // Strip optional UTF-8 BOM (common when files are edited or written by PowerShell 5.1 on Windows).
        let clean = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let mut project: Self =
            serde_json::from_str(clean).map_err(|e| format!("JSON parse error: {e}"))?;
        if project.version == 0 || project.version > PROJECT_FORMAT_VERSION {
            return Err(format!(
                "Unsupported project version: {} (expected <= {})",
                project.version, PROJECT_FORMAT_VERSION
            ));
        }
        project.sanitize();
        Ok(project)
    }
}

/// Repairs malformed skeleton data on project load so invalid external JSON cannot crash
/// traversal, duplicate bone IDs, leave dangling parents, or propagate NaN/infinity.
fn sanitize_character_rig(ch: &mut crate::model::Character) {
    if !ch.root_position.x.is_finite() || !ch.root_position.y.is_finite() {
        ch.root_position = crate::model::Vec2f::ZERO;
    }
    if !ch.rest_root_position.x.is_finite() || !ch.rest_root_position.y.is_finite() {
        ch.rest_root_position = ch.root_position;
    }
    let mut seen = std::collections::HashSet::new();
    ch.bones.retain(|b| seen.insert(b.id));
    for b in &mut ch.bones {
        if !b.length.is_finite() || b.length <= 0.0 {
            b.length = 20.0;
        }
        if !b.local.position.x.is_finite() || !b.local.position.y.is_finite() {
            b.local.position = crate::model::Vec2f::ZERO;
        }
        if !b.rest_position.x.is_finite() || !b.rest_position.y.is_finite() {
            b.rest_position = b.local.position;
        }
        if !b.local.rotation.is_finite() {
            b.local.rotation = 0.0;
        }
        if !b.rest_rotation.is_finite() {
            b.rest_rotation = b.local.rotation;
        }
        if !b.min_rotation.is_finite() {
            b.min_rotation = -std::f32::consts::PI;
        }
        if !b.max_rotation.is_finite() {
            b.max_rotation = std::f32::consts::PI;
        }
        if b.min_rotation > b.max_rotation {
            std::mem::swap(&mut b.min_rotation, &mut b.max_rotation);
        }
    }
    let valid_ids: std::collections::HashSet<u32> = ch.bones.iter().map(|b| b.id).collect();
    for b in &mut ch.bones {
        if let Some(pid) = b.parent {
            if pid == b.id || !valid_ids.contains(&pid) {
                b.parent = None;
            }
        }
    }
    // Break any remaining circular parenting chains deterministically
    let parent_map: std::collections::HashMap<u32, Option<u32>> =
        ch.bones.iter().map(|b| (b.id, b.parent)).collect();
    let mut to_unparent = Vec::new();
    for b in &ch.bones {
        let mut visited = std::collections::HashSet::new();
        let mut cur = Some(b.id);
        while let Some(cid) = cur {
            if !visited.insert(cid) {
                to_unparent.push(b.id);
                break;
            }
            cur = parent_map.get(&cid).copied().flatten();
        }
    }
    for bid in to_unparent {
        if let Some(b) = ch.bone_mut(bid) {
            b.parent = None;
        }
    }
}

fn sanitize_clip(clip: &mut AnimationClip) {
    if !clip.duration.is_finite() || clip.duration < 0.5 {
        clip.duration = 0.5;
    }
    if !clip.fps.is_finite() || clip.fps < 1.0 {
        clip.fps = 30.0;
    }
    let mut prev = 0.;
    clip.blocks.retain(|b| {
        let ok = b.start >= prev && b.end <= clip.duration && b.end > b.start;
        if ok {
            prev = b.end;
        }
        ok
    });
    for kf in &mut clip.keyframes {
        kf.time = kf.time.clamp(0.0, clip.duration);
    }
    clip.keyframes.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

/// Returns the backup path (`<file>.bak`) next to a project file.
pub fn backup_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

/// Returns the autosave recovery path (`<file>.autosave.json`) unique to `path`.
pub fn autosave_path_for(path: &Path) -> PathBuf {
    let trimmed = path.to_string_lossy();
    if trimmed.trim().is_empty() {
        return std::env::temp_dir().join("cartoon_studio_untitled.autosave.json");
    }
    let mut os = path.as_os_str().to_os_string();
    os.push(".autosave.json");
    PathBuf::from(os)
}

/// Guards against accidentally overwriting directories or binary media/source assets with project JSON.
fn ensure_safe_project_target(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("Project destination path cannot be empty.".into());
    }
    if path.is_dir() {
        return Err(format!(
            "Destination '{}' is a folder, not a file. Please choose a .cartoon.json file path.",
            path.display()
        ));
    }
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "wav"
                | "mp3"
                | "ogg"
                | "flac"
                | "mp4"
                | "mov"
                | "ttf"
                | "otf"
                | "ttc"
        ) {
            return Err(format!(
                "Refusing to overwrite media asset '{}' with project JSON. Use a .cartoon.json path.",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Atomically saves a project file:
/// 1. Protects against overwriting media assets.
/// 2. Serializes & writes to a unique sibling temp file and syncs to disk.
/// 3. Re-parses the temp file to guarantee validity before touching the existing project.
/// 4. If an existing valid project exists, copies & verifies `<path>.bak` (propagating errors!).
///    Never overwrites a valid `.bak` with corrupted source content.
/// 5. Atomically promotes temp -> target.
/// 6. Re-validates the promoted target file on disk before returning `Ok`.
///
/// A failed save NEVER destroys the previous valid project file.
pub fn save_project(path: &Path, project: &ProjectFile) -> Result<(), String> {
    save_project_with_fault(path, project, SaveFault::None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveFault {
    None,
    #[cfg(test)]
    AfterTempWrite,
    #[cfg(test)]
    BeforePromote,
}

pub(crate) fn save_project_with_fault(
    path: &Path,
    project: &ProjectFile,
    fault: SaveFault,
) -> Result<(), String> {
    ensure_safe_project_target(path)?;
    let json = project.to_json_pretty()?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create folder {}: {e}", parent.display()))?;
        }
    }

    let tmp = crate::export_verify::temp_sibling_path(path, "save");
    {
        use std::io::Write;
        let mut f = fs::File::create(&tmp)
            .map_err(|e| format!("Could not create temp project file {}: {e}", tmp.display()))?;
        if let Err(e) = f.write_all(json.as_bytes()).and_then(|()| f.sync_all()) {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "Failed writing temp project file {}: {e}",
                tmp.display()
            ));
        }
    }

    #[cfg(test)]
    if fault == SaveFault::AfterTempWrite {
        let _ = fs::remove_file(&tmp);
        return Err("Injected fault after temp write.".into());
    }
    let _ = fault;

    // Re-validate serialized temp file before replacing existing project
    let check_text = match fs::read_to_string(&tmp) {
        Ok(t) => t,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Failed validating temp project file: {e}"));
        }
    };
    if let Err(e) = ProjectFile::from_json(&check_text) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Refused to save invalid project JSON: {e}"));
    }

    // Preserve previous valid project as `.bak` — NEVER swallow backup errors or overwrite valid `.bak` with corrupt source!
    if path.is_file() {
        let existing_is_valid = load_project(path).is_ok();
        if existing_is_valid {
            let bak = backup_path_for(path);
            let bak_tmp = crate::export_verify::temp_sibling_path(&bak, "bak");
            if let Err(e) = fs::copy(path, &bak_tmp) {
                let _ = fs::remove_file(&tmp);
                let _ = fs::remove_file(&bak_tmp);
                return Err(format!(
                    "Failed creating backup copy '{}' before save: {e}",
                    bak.display()
                ));
            }
            if let Err(e) = load_project(&bak_tmp) {
                let _ = fs::remove_file(&tmp);
                let _ = fs::remove_file(&bak_tmp);
                return Err(format!("Backup validation failed before save: {e}"));
            }
            if let Err(e) = crate::export_verify::promote_temp_file(&bak_tmp, &bak) {
                let _ = fs::remove_file(&tmp);
                let _ = fs::remove_file(&bak_tmp);
                return Err(format!("Failed promoting backup '{}': {e}", bak.display()));
            }
        }
    }

    #[cfg(test)]
    if fault == SaveFault::BeforePromote {
        let _ = fs::remove_file(&tmp);
        return Err("Injected fault before promote.".into());
    }

    if let Err(e) = crate::export_verify::promote_temp_file(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    // Post-promotion verification on disk
    if let Err(e) = load_project(path) {
        return Err(format!(
            "Saved file failed post-promotion validation (backup preserved at '{}'): {e}",
            backup_path_for(path).display()
        ));
    }

    // Clear stale autosave file after explicit save succeeds
    let autosave = autosave_path_for(path);
    if autosave.exists() {
        let _ = fs::remove_file(&autosave);
    }
    Ok(())
}

/// Atomically writes an autosave recovery snapshot without destroying any prior valid autosave.
/// Superseded in the desktop app by `crate::recovery::write_recovery_snapshot` (per-document app-data isolation).
#[cfg(test)]
pub fn save_autosave_atomic(project_path: &Path, project: &ProjectFile) -> Result<PathBuf, String> {
    let autosave = autosave_path_for(project_path);
    if let Some(parent) = autosave.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create autosave folder: {e}"))?;
        }
    }
    let json = project.to_json_pretty()?;
    let tmp = crate::export_verify::temp_sibling_path(&autosave, "asv");
    {
        use std::io::Write;
        let mut f = fs::File::create(&tmp)
            .map_err(|e| format!("Could not create autosave temp file: {e}"))?;
        if let Err(e) = f.write_all(json.as_bytes()).and_then(|()| f.sync_all()) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Failed writing autosave temp file: {e}"));
        }
    }
    if let Err(e) = load_project(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Autosave validation failed: {e}"));
    }
    if let Err(e) = crate::export_verify::promote_temp_file(&tmp, &autosave) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed promoting autosave: {e}"));
    }
    Ok(autosave)
}

/// Checks if a newer autosave recovery file exists next to `path`.
#[allow(dead_code)]
pub fn has_recovery_file(path: &Path) -> Option<PathBuf> {
    let p = autosave_path_for(path);
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

pub fn load_project(path: &Path) -> Result<ProjectFile, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    ProjectFile::from_json(&text)
}

/// Attempts to recover a project from `<path>.autosave.json` or `<path>.bak` when primary load fails.
#[allow(dead_code)]
pub fn load_project_with_recovery(path: &Path) -> Result<(ProjectFile, Option<String>), String> {
    match load_project(path) {
        Ok(p) => Ok((p, None)),
        Err(primary_err) => {
            for (label, candidate) in [
                ("autosave", autosave_path_for(path)),
                ("backup (.bak)", backup_path_for(path)),
            ] {
                if candidate.is_file() {
                    if let Ok(p) = load_project(&candidate) {
                        return Ok((
                            p,
                            Some(format!(
                                "Primary file failed ({primary_err}); recovered from {label}: {}",
                                candidate.display()
                            )),
                        ));
                    }
                }
            }
            Err(primary_err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::demo_wave_clip;
    use crate::model::{demo_scene, Vec2f};
    use crate::rig::solve_fk;

    #[test]
    fn project_json_round_trip_preserves_pose_and_animation() {
        let mut scene = demo_scene();
        let ch = &mut scene.characters[0];
        let clip = demo_wave_clip(ch);

        clip.sample_into(1.35, ch);
        let orig_rot_r = ch.bone(7).unwrap().local.rotation;
        let orig_mouth = ch.mouth_shape;
        let orig_blink = ch.blinking;
        let orig_kf_count = clip.keyframes.len();

        let project = ProjectFile::new(scene, clip);
        let json = project.to_json_pretty().expect("serialize project");
        let loaded = ProjectFile::from_json(&json).expect("deserialize project");

        assert_eq!(loaded.version, PROJECT_FORMAT_VERSION);
        assert_eq!(loaded.clip.keyframes.len(), orig_kf_count);
        assert_eq!(loaded.resolve_clips()[&1].keyframes.len(), orig_kf_count);

        let lch = &loaded.scene.characters[0];
        assert!((lch.bone(7).unwrap().local.rotation - orig_rot_r).abs() < 1e-5);
        assert_eq!(lch.mouth_shape, orig_mouth);
        assert_eq!(lch.blinking, orig_blink);

        let mut reset_ch = lch.clone();
        reset_ch.reset_pose();
        let world = solve_fk(&reset_ch);
        assert!((world[&3].rotation - (-std::f32::consts::FRAC_PI_2)).abs() < 1e-4);
    }

    #[test]
    fn load_legacy_single_clip_json_upgrades_to_character_clips() {
        let scene = demo_scene();
        let clip = demo_wave_clip(&scene.characters[0]);
        let expected_keys = clip.keyframes.len();

        // Build legacy JSON without the `character_clips` field.
        let mut value = serde_json::to_value(ProjectFile::new(scene, clip)).unwrap();
        value.as_object_mut().unwrap().remove("character_clips");
        let legacy_json = serde_json::to_string(&value).unwrap();

        let loaded = ProjectFile::from_json(&legacy_json).expect("parse legacy single-clip json");
        assert!(loaded.character_clips.is_empty());
        let resolved = loaded.resolve_clips();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[&1].keyframes.len(), expected_keys);
    }

    #[test]
    fn load_sanitizes_detached_head_and_out_of_range_elbow() {
        let mut scene = demo_scene();
        let ch = &mut scene.characters[0];
        if let Some(head) = ch.bone_mut(3) {
            head.local.position = Vec2f::new(500.0, -300.0);
        }
        if let Some(elbow_l) = ch.bone_mut(5) {
            elbow_l.local.rotation = -1.8;
        }

        let json = ProjectFile::new(scene, AnimationClip::new("Bad", 2.0))
            .to_json_pretty()
            .unwrap();
        let loaded = ProjectFile::from_json(&json).unwrap();
        let lch = &loaded.scene.characters[0];

        assert_eq!(
            lch.bone(3).unwrap().local.position,
            lch.bone(3).unwrap().rest_position
        );
        assert!(lch.bone(5).unwrap().local.rotation >= 0.0);
    }

    #[test]
    fn project_json_round_trip_preserves_skinned_sprite_mesh() {
        use crate::mesh2d::{auto_bind_weights, SpriteMesh};
        use crate::model::SpriteLayer;

        let mut scene = demo_scene();
        let sp = SpriteLayer {
            id: 7,
            name: "SkinnedSleeve".into(),
            path: "sleeve.png".into(),
            bone_id: Some(6),
            character_id: Some(1),
            offset: Vec2f::new(24.0, 0.0),
            rotation: 0.0,
            scale: 1.0,
            flip_x: false,
            opacity: 0.95,
            visible: true,
            z_order: 3,
            mesh: None,
        };
        let mut mesh = SpriteMesh::generate_grid(6, 3);
        auto_bind_weights(
            &mut mesh,
            &sp,
            (96.0, 32.0),
            &scene.characters[0],
            &[6, 7],
            35.0,
        );
        let mut sp_with_mesh = sp;
        sp_with_mesh.mesh = Some(mesh.clone());
        scene.sprites.push(sp_with_mesh);

        let project = ProjectFile::new(scene, AnimationClip::new("MeshTest", 2.0));
        let json = project
            .to_json_pretty()
            .expect("serialize skinned mesh project");
        let loaded = ProjectFile::from_json(&json).expect("deserialize skinned mesh project");

        assert_eq!(loaded.scene.sprites.len(), 1);
        let loaded_mesh = loaded.scene.sprites[0]
            .mesh
            .as_ref()
            .expect("mesh preserved across JSON round-trip");
        assert_eq!(loaded_mesh.cols, 6);
        assert_eq!(loaded_mesh.rows, 3);
        assert_eq!(loaded_mesh.bind_character_id, 1);
        assert_eq!(loaded_mesh.bind_bone_transforms.len(), 2);
        assert_eq!(loaded_mesh.vertices.len(), mesh.vertices.len());
        assert_eq!(loaded_mesh.indices.len(), mesh.indices.len());
        assert_eq!(loaded_mesh.vertices, mesh.vertices);
    }

    #[test]
    fn atomic_save_creates_backup_strips_bom_and_recovers_corrupt_primary() {
        let dir = std::env::temp_dir().join("cm_atomic_save_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let proj_path = dir.join("scene.cartoon.json");

        // Guard against overwriting media assets
        assert!(save_project(
            &dir.join("art.png"),
            &ProjectFile::new(demo_scene(), AnimationClip::new("A", 1.0))
        )
        .is_err());

        // Save v1
        let mut s1 = demo_scene();
        s1.name = "FirstValid".into();
        save_project(
            &proj_path,
            &ProjectFile::new(s1, AnimationClip::new("C1", 2.0)),
        )
        .unwrap();
        assert!(!backup_path_for(&proj_path).exists());

        // Save v2 creates `.bak` holding v1
        let mut s2 = demo_scene();
        s2.name = "SecondValid".into();
        save_project(
            &proj_path,
            &ProjectFile::new(s2, AnimationClip::new("C2", 3.0)),
        )
        .unwrap();
        assert!(backup_path_for(&proj_path).is_file());
        let bak = load_project(&backup_path_for(&proj_path)).unwrap();
        assert_eq!(bak.scene.name, "FirstValid");

        // Failed save (corrupt primary) recovers cleanly from `.bak`
        fs::write(&proj_path, "{corrupt json").unwrap();
        let (recovered, note) = load_project_with_recovery(&proj_path).unwrap();
        assert_eq!(recovered.scene.name, "FirstValid");
        assert!(note.is_some());

        // UTF-8 BOM JSON parses cleanly (PowerShell 5.1 compatibility)
        let bom_json = format!(
            "\u{FEFF}{}",
            ProjectFile::new(demo_scene(), AnimationClip::new("BOM", 1.5))
                .to_json_pretty()
                .unwrap()
        );
        let bom_loaded = ProjectFile::from_json(&bom_json).unwrap();
        assert_eq!(bom_loaded.clip.name, "BOM");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fault_injected_save_preserves_valid_primary_and_backup_and_atomic_autosave() {
        let dir = std::env::temp_dir().join("cm_fault_save_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("work.cartoon.json");

        let mut s1 = demo_scene();
        s1.name = "Original".into();
        save_project(&path, &ProjectFile::new(s1, AnimationClip::new("C1", 2.0))).unwrap();

        let mut s2 = demo_scene();
        s2.name = "Updated".into();
        let p2 = ProjectFile::new(s2, AnimationClip::new("C2", 2.0));

        assert!(save_project_with_fault(&path, &p2, SaveFault::AfterTempWrite).is_err());
        assert_eq!(load_project(&path).unwrap().scene.name, "Original");

        assert!(save_project_with_fault(&path, &p2, SaveFault::BeforePromote).is_err());
        assert_eq!(load_project(&path).unwrap().scene.name, "Original");
        assert_eq!(
            load_project(&backup_path_for(&path)).unwrap().scene.name,
            "Original"
        );

        // Corrupt primary must NOT overwrite valid `.bak` when a new save succeeds
        fs::write(&path, "{broken").unwrap();
        save_project(&path, &p2).unwrap();
        assert_eq!(load_project(&path).unwrap().scene.name, "Updated");
        assert_eq!(
            load_project(&backup_path_for(&path)).unwrap().scene.name,
            "Original"
        );

        // Atomic autosave creates valid recovery snapshot
        let mut s3 = demo_scene();
        s3.name = "Autosaved".into();
        let asv = save_autosave_atomic(&path, &ProjectFile::new(s3, AnimationClip::new("C3", 2.0)))
            .unwrap();
        assert_eq!(load_project(&asv).unwrap().scene.name, "Autosaved");

        // Spaces + Unicode filename round-trip
        let uni_path = dir.join("मेरा कार्टून प्रोजेक्ट v1.cartoon.json");
        save_project(&uni_path, &p2).unwrap();
        assert_eq!(load_project(&uni_path).unwrap().scene.name, "Updated");

        // Malformed skeleton (duplicate ID, missing parent, cycle, NaN) is safely repaired on load!
        let mut bad_scene = demo_scene();
        let dup = bad_scene.characters[0].bones[2].clone();
        bad_scene.characters[0].bones.push(dup);
        bad_scene.characters[0].bones[0].parent = Some(2); // cycle with torso
        bad_scene.characters[0].bones[3].parent = Some(99999); // dangling parent
        bad_scene.characters[0].bones[3].length = -10.0;
        let bad_proj = ProjectFile::new(bad_scene, AnimationClip::new("Bad", 1.0));
        let json = serde_json::to_string(&bad_proj).unwrap();
        let loaded = ProjectFile::from_json(&json).unwrap();
        assert!(
            loaded.scene.characters[0].validate_rig().is_empty(),
            "Loaded project must be repaired: {:?}",
            loaded.scene.characters[0].validate_rig()
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
