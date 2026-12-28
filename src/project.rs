use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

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
        if d.is_finite() { d.max(0.5) } else { 3.0 }
    }

    /// Ensures loaded data satisfies runtime invariants (joint limits, pinned neck, sorted keyframes).
    pub fn sanitize(&mut self) {
        for ch in &mut self.scene.characters {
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
        let mut project: Self =
            serde_json::from_str(text).map_err(|e| format!("JSON parse error: {e}"))?;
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

fn sanitize_clip(clip: &mut AnimationClip) {
    if !clip.duration.is_finite() || clip.duration < 0.5 {
        clip.duration = 0.5;
    }
    if !clip.fps.is_finite() || clip.fps < 1.0 {
        clip.fps = 30.0;
    }
    for kf in &mut clip.keyframes {
        kf.time = kf.time.clamp(0.0, clip.duration);
    }
    clip.keyframes
        .sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
}

pub fn save_project(path: &Path, project: &ProjectFile) -> Result<(), String> {
    let json = project.to_json_pretty()?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create folder {}: {e}", parent.display()))?;
        }
    }
    fs::write(path, json).map_err(|e| format!("Could not write {}: {e}", path.display()))
}

pub fn load_project(path: &Path) -> Result<ProjectFile, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    ProjectFile::from_json(&text)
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

        assert_eq!(lch.bone(3).unwrap().local.position, lch.bone(3).unwrap().rest_position);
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
        auto_bind_weights(&mut mesh, &sp, (96.0, 32.0), &scene.characters[0], &[6, 7], 35.0);
        let mut sp_with_mesh = sp;
        sp_with_mesh.mesh = Some(mesh.clone());
        scene.sprites.push(sp_with_mesh);

        let project = ProjectFile::new(scene, AnimationClip::new("MeshTest", 2.0));
        let json = project.to_json_pretty().expect("serialize skinned mesh project");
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
}
