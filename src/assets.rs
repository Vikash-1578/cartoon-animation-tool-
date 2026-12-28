use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::anim::AnimationClip;
use crate::model::Scene;
use crate::story::StoryFile;
use std::collections::BTreeMap;

/// Maximum allowed image dimension (width or height) to guard against decompression bombs.
pub const MAX_IMAGE_DIM: u32 = 8192;
/// Maximum allowed image file size on disk (64 MiB).
pub const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum allowed audio file size on disk (256 MiB).
pub const MAX_AUDIO_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum allowed font file size on disk (64 MiB).
pub const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetKind {
    Background,
    Sprite,
    MeshTexture,
    Audio,
    Font,
}

impl AssetKind {
    pub fn label(self) -> &'static str {
        match self {
            AssetKind::Background => "Background",
            AssetKind::Sprite => "Sprite",
            AssetKind::MeshTexture => "Mesh Texture",
            AssetKind::Audio => "Audio",
            AssetKind::Font => "Font",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetStatus {
    Ok,
    Missing,
    InvalidFormat,
    Corrupt,
    Oversized,
    Unsupported,
}

impl AssetStatus {
    pub fn is_ok(self) -> bool {
        self == AssetStatus::Ok
    }

    pub fn label(self) -> &'static str {
        match self {
            AssetStatus::Ok => "OK",
            AssetStatus::Missing => "Missing",
            AssetStatus::InvalidFormat => "Invalid Format",
            AssetStatus::Corrupt => "Corrupt",
            AssetStatus::Oversized => "Oversized",
            AssetStatus::Unsupported => "Unsupported",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetEntry {
    pub raw_path: String,
    pub resolved_path: String,
    pub kind: AssetKind,
    pub owner: String,
    pub status: AssetStatus,
    pub required: bool,
    pub message: String,
    pub recovery_hint: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AssetReport {
    pub entries: Vec<AssetEntry>,
}

impl AssetReport {
    pub fn has_blocking_errors(&self) -> bool {
        self.entries.iter().any(|e| e.required && !e.status.is_ok())
    }

    #[allow(dead_code)]
    pub fn blocking_entries(&self) -> Vec<&AssetEntry> {
        self.entries
            .iter()
            .filter(|e| e.required && !e.status.is_ok())
            .collect()
    }

    pub fn summary(&self) -> String {
        let total = self.entries.len();
        let bad = self.entries.iter().filter(|e| !e.status.is_ok()).count();
        if bad == 0 {
            format!("All {total} asset(s) validated OK.")
        } else {
            let mut lines = vec![format!("{bad}/{total} asset(s) failed validation:")];
            for e in self.entries.iter().filter(|e| !e.status.is_ok()) {
                lines.push(format!(
                    "  [{}] {} ({}) — {} | Path: {} | Fix: {}",
                    e.status.label(),
                    e.kind.label(),
                    e.owner,
                    e.message,
                    e.raw_path,
                    e.recovery_hint
                ));
            }
            lines.join("\n")
        }
    }
}

/// Resolves an asset path relative to `project_dir` if it is not already absolute.
pub fn resolve_asset_path(raw: &str, project_dir: Option<&Path>) -> PathBuf {
    let trimmed = raw.trim();
    let p = Path::new(trimmed);
    if p.is_absolute() {
        p.to_path_buf()
    } else if let Some(base) = project_dir {
        base.join(p)
    } else {
        p.to_path_buf()
    }
}

/// Converts an absolute path to a portable project-relative path (forward slashes) when inside `project_dir`.
#[allow(dead_code)]
pub fn to_portable_path(asset_path: &Path, project_dir: &Path) -> String {
    if let Ok(rel) = asset_path.strip_prefix(project_dir) {
        return rel.to_string_lossy().replace('\\', "/");
    }
    asset_path.to_string_lossy().replace('\\', "/")
}

/// Validates a single image asset (PNG or JPEG): existence, size, format, dimensions, and decodability.
pub fn validate_image_asset(
    raw_path: &str,
    kind: AssetKind,
    owner: &str,
    required: bool,
    project_dir: Option<&Path>,
) -> AssetEntry {
    let resolved = resolve_asset_path(raw_path, project_dir);
    let resolved_str = resolved.to_string_lossy().to_string();

    if !resolved.exists() {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind,
            owner: owner.to_string(),
            status: AssetStatus::Missing,
            required,
            message: "Image file not found on disk.".into(),
            recovery_hint:
                "Relink this file in the Studio inspector or restore it next to the project.".into(),
        };
    }

    let meta = match fs::metadata(&resolved) {
        Ok(m) if m.is_file() => m,
        Ok(_) => {
            return AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind,
                owner: owner.to_string(),
                status: AssetStatus::InvalidFormat,
                required,
                message: "Path points to a directory, not an image file.".into(),
                recovery_hint: "Select a valid PNG or JPEG file.".into(),
            };
        }
        Err(e) => {
            return AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind,
                owner: owner.to_string(),
                status: AssetStatus::Missing,
                required,
                message: format!("Cannot inspect image metadata: {e}"),
                recovery_hint: "Verify file permissions and path.".into(),
            };
        }
    };

    if meta.len() == 0 {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind,
            owner: owner.to_string(),
            status: AssetStatus::Corrupt,
            required,
            message: "Image file is empty (0 bytes).".into(),
            recovery_hint: "Re-export or replace the image file.".into(),
        };
    }

    if meta.len() > MAX_IMAGE_BYTES {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind,
            owner: owner.to_string(),
            status: AssetStatus::Oversized,
            required,
            message: format!(
                "Image file exceeds {} MiB limit ({} bytes).",
                MAX_IMAGE_BYTES / (1024 * 1024),
                meta.len()
            ),
            recovery_hint: "Resize or compress the image before importing.".into(),
        };
    }

    let ext = resolved
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind,
            owner: owner.to_string(),
            status: AssetStatus::Unsupported,
            required,
            message: format!("Unsupported image extension '.{ext}' (supported: PNG, JPG, JPEG)."),
            recovery_hint: "Convert the image to PNG or JPEG.".into(),
        };
    }

    match image::image_dimensions(&resolved) {
        Ok((w, h)) => {
            if w == 0 || h == 0 {
                return AssetEntry {
                    raw_path: raw_path.to_string(),
                    resolved_path: resolved_str,
                    kind,
                    owner: owner.to_string(),
                    status: AssetStatus::Corrupt,
                    required,
                    message: "Image reports zero width or height.".into(),
                    recovery_hint: "Replace with a valid image file.".into(),
                };
            }
            if w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
                return AssetEntry {
                    raw_path: raw_path.to_string(),
                    resolved_path: resolved_str,
                    kind,
                    owner: owner.to_string(),
                    status: AssetStatus::Oversized,
                    required,
                    message: format!(
                        "Image dimensions {w}x{h} exceed max {MAX_IMAGE_DIM}x{MAX_IMAGE_DIM}."
                    ),
                    recovery_hint: "Downscale the image to 8192px or less per side.".into(),
                };
            }
        }
        Err(e) => {
            return AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind,
                owner: owner.to_string(),
                status: AssetStatus::Corrupt,
                required,
                message: format!("Failed reading image header: {e}"),
                recovery_hint: "File may be corrupt or misnamed; re-export as PNG/JPEG.".into(),
            };
        }
    }

    match image::open(&resolved) {
        Ok(_) => AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind,
            owner: owner.to_string(),
            status: AssetStatus::Ok,
            required,
            message: "Valid image.".into(),
            recovery_hint: String::new(),
        },
        Err(e) => AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind,
            owner: owner.to_string(),
            status: AssetStatus::Corrupt,
            required,
            message: format!("Image decode failed: {e}"),
            recovery_hint: "Replace or re-save the image file.".into(),
        },
    }
}

/// Validates an audio asset (WAV header strictly, or non-WAV formats checked for support/existence).
pub fn validate_audio_asset(
    raw_path: &str,
    owner: &str,
    required: bool,
    project_dir: Option<&Path>,
) -> AssetEntry {
    let resolved = resolve_asset_path(raw_path, project_dir);
    let resolved_str = resolved.to_string_lossy().to_string();

    if !resolved.exists() {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind: AssetKind::Audio,
            owner: owner.to_string(),
            status: AssetStatus::Missing,
            required,
            message: "Audio file not found on disk.".into(),
            recovery_hint: "Relink the audio file or mute/remove the audio track.".into(),
        };
    }

    let meta = match fs::metadata(&resolved) {
        Ok(m) if m.is_file() => m,
        _ => {
            return AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind: AssetKind::Audio,
                owner: owner.to_string(),
                status: AssetStatus::InvalidFormat,
                required,
                message: "Audio path is not a readable file.".into(),
                recovery_hint: "Select a valid .wav/.mp3/.ogg/.flac audio file.".into(),
            };
        }
    };

    if meta.len() == 0 {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind: AssetKind::Audio,
            owner: owner.to_string(),
            status: AssetStatus::Corrupt,
            required,
            message: "Audio file is empty (0 bytes).".into(),
            recovery_hint: "Replace the audio file with a valid recording.".into(),
        };
    }
    if meta.len() > MAX_AUDIO_BYTES {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind: AssetKind::Audio,
            owner: owner.to_string(),
            status: AssetStatus::Oversized,
            required,
            message: format!(
                "Audio file exceeds {} MiB limit.",
                MAX_AUDIO_BYTES / (1024 * 1024)
            ),
            recovery_hint: "Trim or compress the audio file.".into(),
        };
    }

    let ext = resolved
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if !matches!(
        ext.as_str(),
        "wav" | "wave" | "mp3" | "ogg" | "flac" | "m4a" | "aac"
    ) {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind: AssetKind::Audio,
            owner: owner.to_string(),
            status: AssetStatus::Unsupported,
            required,
            message: format!("Unsupported audio format '.{ext}'."),
            recovery_hint: "Convert audio to PCM .wav via FFmpeg.".into(),
        };
    }

    if ext == "wav" || ext == "wave" {
        match crate::lipsync::probe_wav_metadata(&resolved) {
            Ok((dur, sr, ch, bits)) => AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind: AssetKind::Audio,
                owner: owner.to_string(),
                status: AssetStatus::Ok,
                required,
                message: format!("Valid PCM WAV ({dur:.2}s, {sr}Hz, {ch}ch, {bits}-bit)."),
                recovery_hint: String::new(),
            },
            Err(e) => AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind: AssetKind::Audio,
                owner: owner.to_string(),
                status: AssetStatus::Corrupt,
                required,
                message: e,
                recovery_hint: "Re-export audio as uncompressed 16-bit PCM .wav.".into(),
            },
        }
    } else {
        // Validate non-WAV containers with ffprobe when available
        match crate::export_verify::probe_audio_duration(&resolved) {
            Ok(dur) => AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind: AssetKind::Audio,
                owner: owner.to_string(),
                status: AssetStatus::Ok,
                required,
                message: format!("Valid {ext} audio ({dur:.2}s)."),
                recovery_hint: String::new(),
            },
            Err(e) => AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind: AssetKind::Audio,
                owner: owner.to_string(),
                status: AssetStatus::Corrupt,
                required,
                message: format!("FFprobe failed on audio: {e}"),
                recovery_hint: "Replace or convert the audio file to PCM .wav.".into(),
            },
        }
    }
}

/// Validates a font file (`.ttf`, `.otf`, `.ttc`) using magic bytes.
pub fn validate_font_asset(
    raw_path: &str,
    owner: &str,
    required: bool,
    project_dir: Option<&Path>,
) -> AssetEntry {
    let resolved = resolve_asset_path(raw_path, project_dir);
    let resolved_str = resolved.to_string_lossy().to_string();

    if !resolved.exists() {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind: AssetKind::Font,
            owner: owner.to_string(),
            status: AssetStatus::Missing,
            required,
            message: "Font file not found on disk.".into(),
            recovery_hint: "Select a valid system .ttf/.otf/.ttc font or clear subtitle_font_path."
                .into(),
        };
    }

    let bytes = match fs::read(&resolved) {
        Ok(b) => b,
        Err(e) => {
            return AssetEntry {
                raw_path: raw_path.to_string(),
                resolved_path: resolved_str,
                kind: AssetKind::Font,
                owner: owner.to_string(),
                status: AssetStatus::Missing,
                required,
                message: format!("Cannot read font file: {e}"),
                recovery_hint: "Check file permissions.".into(),
            };
        }
    };

    if bytes.len() as u64 > MAX_FONT_BYTES {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind: AssetKind::Font,
            owner: owner.to_string(),
            status: AssetStatus::Oversized,
            required,
            message: "Font file exceeds size limit.".into(),
            recovery_hint: "Use a smaller font file.".into(),
        };
    }

    let valid_magic = bytes.len() >= 4
        && (bytes[0..4] == [0x00, 0x01, 0x00, 0x00]
            || &bytes[0..4] == b"OTTO"
            || &bytes[0..4] == b"ttcf"
            || &bytes[0..4] == b"true");
    if !valid_magic {
        return AssetEntry {
            raw_path: raw_path.to_string(),
            resolved_path: resolved_str,
            kind: AssetKind::Font,
            owner: owner.to_string(),
            status: AssetStatus::Corrupt,
            required,
            message: "File does not have a valid TrueType/OpenType/TTC header.".into(),
            recovery_hint: "Provide a genuine .ttf, .otf, or .ttc font file.".into(),
        };
    }

    AssetEntry {
        raw_path: raw_path.to_string(),
        resolved_path: resolved_str,
        kind: AssetKind::Font,
        owner: owner.to_string(),
        status: AssetStatus::Ok,
        required,
        message: "Valid font file.".into(),
        recovery_hint: String::new(),
    }
}

/// Validates all assets referenced by a scene and its per-character animation clips.
pub fn validate_scene_assets(
    scene: &Scene,
    clips: &BTreeMap<u32, AnimationClip>,
    project_dir: Option<&Path>,
) -> AssetReport {
    let mut entries = Vec::new();

    if let Some(ref bg) = scene.bg_image_path {
        if !bg.trim().is_empty() {
            entries.push(validate_image_asset(
                bg,
                AssetKind::Background,
                &format!("Scene '{}'", scene.name),
                true,
                project_dir,
            ));
        }
    }

    for sp in &scene.sprites {
        if !sp.visible {
            continue;
        }
        let kind = if sp.mesh.is_some() {
            AssetKind::MeshTexture
        } else {
            AssetKind::Sprite
        };
        entries.push(validate_image_asset(
            &sp.path,
            kind,
            &format!("Sprite '{}' (#{})", sp.name, sp.id),
            true,
            project_dir,
        ));
    }

    for track in &scene.audio_tracks {
        if track.muted || track.path.trim().is_empty() {
            continue;
        }
        entries.push(validate_audio_asset(
            &track.path,
            &format!("Audio track '{}'", track.name),
            true,
            project_dir,
        ));
    }

    for (&cid, clip) in clips {
        if let Some(ref ap) = clip.audio_path {
            if !ap.trim().is_empty() {
                let cname = scene
                    .character(cid)
                    .map(|c| c.name.as_str())
                    .unwrap_or("Unknown");
                entries.push(validate_audio_asset(
                    ap,
                    &format!("Clip '{}' ({cname})", clip.name),
                    true,
                    project_dir,
                ));
            }
        }
    }

    AssetReport { entries }
}

/// Validates all assets across a multi-shot `StoryFile`.
pub fn validate_story_assets(story: &StoryFile, project_dir: Option<&Path>) -> AssetReport {
    let mut entries = Vec::new();

    if let Some(ref font) = story.subtitle_font_path {
        if !font.trim().is_empty() {
            entries.push(validate_font_asset(
                font,
                &format!("Story '{}' subtitle font", story.title),
                true,
                project_dir,
            ));
        }
    }

    for track in &story.audio_tracks {
        if track.muted || track.path.trim().is_empty() {
            continue;
        }
        entries.push(validate_audio_asset(
            &track.path,
            &format!("Story audio '{}'", track.name),
            true,
            project_dir,
        ));
    }

    for (idx, shot) in story.shots.iter().enumerate() {
        let mut shot_report =
            validate_scene_assets(&shot.scene, &shot.character_clips, project_dir);
        for e in &mut shot_report.entries {
            e.owner = format!("Shot {} '{}' / {}", idx + 1, shot.name, e.owner);
        }
        entries.extend(shot_report.entries);

        for track in &shot.audio_tracks {
            if track.muted || track.path.trim().is_empty() {
                continue;
            }
            entries.push(validate_audio_asset(
                &track.path,
                &format!("Shot {} '{}' audio '{}'", idx + 1, shot.name, track.name),
                true,
                project_dir,
            ));
        }
    }

    AssetReport { entries }
}

/// Replaces all references to `old_path` inside `scene` and `clips` with `new_path`.
/// Returns how many references were updated.
#[allow(dead_code)]
pub fn relink_asset_in_scene(
    scene: &mut Scene,
    clips: &mut BTreeMap<u32, AnimationClip>,
    old_path: &str,
    new_path: &str,
) -> usize {
    let mut count = 0usize;
    let old = old_path.trim();
    if let Some(ref mut bg) = scene.bg_image_path {
        if bg.trim() == old {
            *bg = new_path.to_string();
            count += 1;
        }
    }
    for sp in &mut scene.sprites {
        if sp.path.trim() == old {
            sp.path = new_path.to_string();
            count += 1;
        }
    }
    for tr in &mut scene.audio_tracks {
        if tr.path.trim() == old {
            tr.path = new_path.to_string();
            count += 1;
        }
    }
    for clip in clips.values_mut() {
        if let Some(ref mut ap) = clip.audio_path {
            if ap.trim() == old {
                *ap = new_path.to_string();
                count += 1;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{blank_scene, SpriteLayer, Vec2f};

    #[test]
    fn missing_and_corrupt_assets_are_detected_and_block_export() {
        let mut scene = blank_scene();
        scene.bg_image_path = Some("Z:/definitely_missing_bg_999.png".into());

        let corrupt_png = std::env::temp_dir().join("cm_corrupt_asset_test.png");
        fs::write(&corrupt_png, b"not a real png!").unwrap();
        scene.sprites.push(SpriteLayer {
            id: 1,
            name: "BadSprite".into(),
            path: corrupt_png.to_string_lossy().into_owned(),
            bone_id: None,
            character_id: None,
            offset: Vec2f::ZERO,
            rotation: 0.0,
            scale: 1.0,
            flip_x: false,
            opacity: 1.0,
            visible: true,
            z_order: 1,
            mesh: None,
        });

        let report = validate_scene_assets(&scene, &BTreeMap::new(), None);
        let _ = fs::remove_file(&corrupt_png);

        assert!(report.has_blocking_errors());
        assert_eq!(report.blocking_entries().len(), 2);
        assert_eq!(report.entries[0].status, AssetStatus::Missing);
        assert_eq!(report.entries[1].status, AssetStatus::Corrupt);
    }

    #[test]
    fn relative_asset_resolution_and_relinking_work() {
        let dir = std::env::temp_dir().join("cm_asset_rel_test");
        let _ = fs::create_dir_all(&dir);
        let img_path = dir.join("valid_bg.png");
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
        img.save(&img_path).unwrap();

        let mut scene = blank_scene();
        scene.bg_image_path = Some("valid_bg.png".into());
        let report = validate_scene_assets(&scene, &BTreeMap::new(), Some(&dir));
        assert!(!report.has_blocking_errors(), "{}", report.summary());
        assert_eq!(to_portable_path(&img_path, &dir), "valid_bg.png");

        let mut clips = BTreeMap::new();
        let n = relink_asset_in_scene(&mut scene, &mut clips, "valid_bg.png", "new_bg.png");
        assert_eq!(n, 1);
        assert_eq!(scene.bg_image_path.as_deref(), Some("new_bg.png"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn font_validation_rejects_corrupt_font() {
        let bad_font = std::env::temp_dir().join("cm_bad_font.ttf");
        fs::write(&bad_font, b"GARBAGE").unwrap();
        let entry = validate_font_asset(&bad_font.to_string_lossy(), "Story", true, None);
        let _ = fs::remove_file(&bad_font);
        assert_eq!(entry.status, AssetStatus::Corrupt);
    }
}
