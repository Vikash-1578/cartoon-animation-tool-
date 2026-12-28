use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::anim::AnimationClip;
use crate::model::Scene;

pub const PROJECT_FORMAT_VERSION: u32 = 1;

/// Complete serializable cartoon project (scene, pose, and timeline animation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub version: u32,
    pub scene: Scene,
    pub clip: AnimationClip,
}

impl ProjectFile {
    pub fn new(scene: Scene, clip: AnimationClip) -> Self {
        Self {
            version: PROJECT_FORMAT_VERSION,
            scene,
            clip,
        }
    }

    /// Ensures loaded data satisfies runtime invariants (joint limits, pinned neck, sorted keyframes).
    pub fn sanitize(&mut self) {
        for ch in &mut self.scene.characters {
            ch.enforce_all_constraints();
        }
        if !self.clip.duration.is_finite() || self.clip.duration < 0.5 {
            self.clip.duration = 0.5;
        }
        if !self.clip.fps.is_finite() || self.clip.fps < 1.0 {
            self.clip.fps = 30.0;
        }
        for kf in &mut self.clip.keyframes {
            kf.time = kf.time.clamp(0.0, self.clip.duration);
        }
        self.clip
            .keyframes
            .sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    }

    /// Serializes this project to pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("JSON serialize error: {e}"))
    }

    /// Parses and sanitizes a project from JSON text.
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

/// Saves a project file to disk as pretty-printed JSON.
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

/// Loads and validates a project file from disk.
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

        // Pose Chintu mid-wave and capture exact pose.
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

        let lch = &loaded.scene.characters[0];
        assert!((lch.bone(7).unwrap().local.rotation - orig_rot_r).abs() < 1e-5);
        assert_eq!(lch.mouth_shape, orig_mouth);
        assert_eq!(lch.blinking, orig_blink);

        // Reset Pose must still stand straight after loading.
        let mut reset_ch = lch.clone();
        reset_ch.reset_pose();
        let world = solve_fk(&reset_ch);
        assert!((world[&3].rotation - (-std::f32::consts::FRAC_PI_2)).abs() < 1e-4);
    }

    #[test]
    fn load_sanitizes_detached_head_and_out_of_range_elbow() {
        let mut scene = demo_scene();
        let ch = &mut scene.characters[0];
        // Intentionally corrupt saved data before serializing.
        if let Some(head) = ch.bone_mut(3) {
            head.local.position = Vec2f::new(500.0, -300.0);
        }
        if let Some(elbow_l) = ch.bone_mut(5) {
            elbow_l.local.rotation = -1.8; // backward bend (illegal)
        }

        let json = ProjectFile::new(scene, AnimationClip::new("Bad", 2.0))
            .to_json_pretty()
            .unwrap();
        let loaded = ProjectFile::from_json(&json).unwrap();
        let lch = &loaded.scene.characters[0];

        assert_eq!(lch.bone(3).unwrap().local.position, lch.bone(3).unwrap().rest_position);
        assert!(lch.bone(5).unwrap().local.rotation >= 0.0);
    }
}
