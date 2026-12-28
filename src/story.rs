use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::anim::{demo_talk_clip, AnimationClip, Easing, Keyframe};
use crate::export::{render_frame_rgba_cached, ExportConfig};
use crate::lipsync::generate_text_lipsync;
use crate::sprites::ImageCache;
use crate::model::{
    preset_dada, preset_ramesh, preset_sita, Camera2D, ColorRgba, Expression, MouthShape,
    PlaceKind, Prop, PropKind, Scene, Vec2f,
};

/// A single shot in a multi-scene Hindi Kahani / 2D cartoon story.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoryShot {
    pub name: String,
    pub duration: f32,
    pub scene: Scene,
    /// Per-character animation + lip-sync tracks keyed by character id.
    #[serde(default)]
    pub character_clips: BTreeMap<u32, AnimationClip>,
    #[serde(default)]
    pub camera_start: Camera2D,
    #[serde(default)]
    pub camera_end: Camera2D,
    #[serde(default)]
    pub fade_in: f32,
    #[serde(default)]
    pub fade_out: f32,
    /// Optional subtitle text displayed during this shot when `subtitle_font_path` is set.
    #[serde(default)]
    pub subtitle: Option<String>,
}

/// Complete multi-shot cartoon story project (lightweight JSON, zero heavy assets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoryFile {
    pub version: u32,
    pub title: String,
    /// Optional path to a `.ttf` / `.otf` / `.ttc` font file for FFmpeg subtitle rendering.
    /// If `None` or missing on disk, subtitles are skipped cleanly (cross-platform safe).
    #[serde(default)]
    pub subtitle_font_path: Option<String>,
    pub shots: Vec<StoryShot>,
}

impl StoryFile {
    pub fn total_duration(&self) -> f32 {
        self.shots.iter().map(|s| s.duration.max(0.2)).sum()
    }
}

/// Escapes a string safely for FFmpeg `drawtext` filter option values.
pub fn escape_drawtext(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("\\'"),
            '%' => out.push_str("\\%"),
            '\r' | '\n' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Builds FFmpeg `drawtext` filters for each shot that has a subtitle when a valid font file is provided.
/// Returns an empty `Vec` if no font path is configured or the font file does not exist.
pub fn build_subtitle_filters(story: &StoryFile, height: u32) -> Vec<String> {
    let Some(font_raw) = story.subtitle_font_path.as_deref() else {
        return Vec::new();
    };
    let font_trimmed = font_raw.trim();
    if font_trimmed.is_empty() || !Path::new(font_trimmed).exists() {
        return Vec::new();
    }

    let font_escaped = escape_drawtext(&font_trimmed.replace('\\', "/"));
    let font_size = (height / 24).max(18);
    let mut filters = Vec::new();
    let mut t_start = 0.0_f32;

    for shot in &story.shots {
        let dur = shot.duration.max(0.2);
        let t_end = t_start + dur;
        if let Some(sub) = shot.subtitle.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let text_escaped = escape_drawtext(sub);
            filters.push(format!(
                "drawtext=fontfile='{font_escaped}':text='{text_escaped}':fontcolor=white:fontsize={font_size}:borderw=3:bordercolor=black@0.75:box=1:boxcolor=black@0.38:boxborderw=10:x=(w-text_w)/2:y=h-th-24:enable='between(t,{t_start:.3},{t_end:.3})'"
            ));
        }
        t_start = t_end;
    }

    filters
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn apply_fade(rgba: &mut [u8], factor: f32) {
    let k = factor.clamp(0.0, 1.0);
    if k >= 0.999 {
        return;
    }
    for px in rgba.chunks_exact_mut(4) {
        px[0] = (px[0] as f32 * k) as u8;
        px[1] = (px[1] as f32 * k) as u8;
        px[2] = (px[2] as f32 * k) as u8;
    }
}

/// Exports a full multi-shot story with smooth camera moves, per-character lip-sync,
/// animated steam/fire VFX, and cross-shot fades straight into one H.264 `.mp4`.
pub fn export_story_mp4(
    story: &StoryFile,
    output_path: &Path,
    config: &ExportConfig,
) -> Result<usize, String> {
    let w = config.width.max(160) & !1;
    let h = config.height.max(160) & !1;
    let fps = config.fps.clamp(1, 60);

    // Cross-platform optional subtitle overlays (skipped cleanly when no font path is configured).
    let vf_parts = build_subtitle_filters(story, h);

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-vcodec",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{w}x{h}"),
        "-r",
        &fps.to_string(),
        "-i",
        "-",
    ]);
    if !vf_parts.is_empty() {
        cmd.args(["-vf", &vf_parts.join(",")]);
    }
    cmd.args([
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-preset",
        "veryfast",
        "-crf",
        "20",
        "-movflags",
        "+faststart",
    ]);
    cmd.arg(output_path);

    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start ffmpeg: {e}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Could not open ffmpeg stdin".to_string())?;

    let mut cache = ImageCache::default();
    let mut total_written = 0usize;
    let mut global_time = 0.0_f32;

    for shot in &story.shots {
        let dur = shot.duration.max(0.2);
        let frames = ((dur * fps as f32).ceil() as usize).max(1);
        let mut frame_scene = shot.scene.clone();

        for i in 0..frames {
            let local_t = (i as f32 / fps as f32).min(dur);
            let frac = Easing::Smooth.apply((local_t / dur).clamp(0.0, 1.0));

            frame_scene.camera.position.x = lerp(shot.camera_start.position.x, shot.camera_end.position.x, frac);
            frame_scene.camera.position.y = lerp(shot.camera_start.position.y, shot.camera_end.position.y, frac);
            frame_scene.camera.zoom = lerp(shot.camera_start.zoom, shot.camera_end.zoom, frac).max(0.25);

            for ch in &mut frame_scene.characters {
                if let Some(clip) = shot.character_clips.get(&ch.id) {
                    clip.sample_into(local_t, ch);
                }
            }

            let mut rgba = render_frame_rgba_cached(&frame_scene, w, h, global_time + local_t, &mut cache);

            let mut brightness = 1.0_f32;
            if shot.fade_in > 0.01 && local_t < shot.fade_in {
                brightness = brightness.min((local_t / shot.fade_in).clamp(0.0, 1.0));
            }
            if shot.fade_out > 0.01 && dur - local_t < shot.fade_out {
                brightness = brightness.min(((dur - local_t) / shot.fade_out).clamp(0.0, 1.0));
            }
            apply_fade(&mut rgba, brightness);

            stdin
                .write_all(&rgba)
                .map_err(|e| format!("Failed writing frame {total_written} to ffmpeg: {e}"))?;
            total_written += 1;
        }

        global_time += dur;
    }

    drop(stdin);
    let out = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for ffmpeg: {e}"))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("ffmpeg failed: {}", err.lines().last().unwrap_or("unknown error")));
    }

    Ok(total_written)
}

/// Builds a lightweight 2-shot "Jungle Dhaba" Hindi Kahani showcase story.
pub fn demo_jungle_dhaba_story() -> StoryFile {
    let mut base_scene = Scene {
        name: "Jungle Dhaba".into(),
        place: PlaceKind::JungleVillage,
        sky_top: ColorRgba::rgb(78, 172, 232),
        sky_bottom: ColorRgba::rgb(218, 244, 210),
        hill_color: ColorRgba::rgb(92, 158, 86),
        ground_color: ColorRgba::rgb(168, 128, 82),
        characters: Vec::new(),
        props: vec![
            Prop {
                id: 1,
                name: "Bamboo Hut".into(),
                kind: PropKind::Hut,
                position: Vec2f::new(275.0, 183.0),
                scale: 1.05,
                color: ColorRgba::rgb(214, 174, 102),
                behind: true,
            },
            Prop {
                id: 2,
                name: "Dhaba Signboard".into(),
                kind: PropKind::Signboard,
                position: Vec2f::new(-245.0, 183.0),
                scale: 1.05,
                color: ColorRgba::rgb(186, 134, 78),
                behind: true,
            },
            Prop {
                id: 3,
                name: "Chulha Fire".into(),
                kind: PropKind::Chulha,
                position: Vec2f::new(-265.0, 183.0),
                scale: 1.05,
                color: ColorRgba::rgb(142, 92, 58),
                behind: true,
            },
            Prop {
                id: 4,
                name: "Handi Pot".into(),
                kind: PropKind::ClayPot,
                position: Vec2f::new(-165.0, 183.0),
                scale: 0.95,
                color: ColorRgba::rgb(172, 86, 46),
                behind: false,
            },
            Prop {
                id: 5,
                name: "Jungle Tree L".into(),
                kind: PropKind::Tree,
                position: Vec2f::new(-375.0, 183.0),
                scale: 1.25,
                color: ColorRgba::rgb(58, 148, 62),
                behind: true,
            },
            Prop {
                id: 6,
                name: "Jungle Bush".into(),
                kind: PropKind::Bush,
                position: Vec2f::new(195.0, 183.0),
                scale: 0.95,
                color: ColorRgba::rgb(72, 162, 70),
                behind: true,
            },
        ],
        camera: Camera2D::default(),
        bg_image_path: None,
        sprites: Vec::new(),
        strokes: Vec::new(),
        show_builtin_shapes: true,
    };

    // Characters with relaxed natural poses (NOT stiff A-poses!)
    let mut ramesh = preset_ramesh(1, Vec2f::new(-55.0, 46.0));
    ramesh.scale = 1.02;
    ramesh.bone_mut(4).unwrap().set_rotation_clamped(-2.72);
    ramesh.bone_mut(5).unwrap().set_rotation_clamped(0.55);
    ramesh.bone_mut(6).unwrap().set_rotation_clamped(1.88);
    ramesh.bone_mut(7).unwrap().set_rotation_clamped(-1.15);

    let mut sita = preset_sita(2, Vec2f::new(150.0, 52.0));
    sita.flip_x = true;
    sita.scale = 0.94;
    sita.expression = Expression::Surprised;
    sita.bone_mut(4).unwrap().set_rotation_clamped(-2.75);
    sita.bone_mut(5).unwrap().set_rotation_clamped(0.65);
    sita.bone_mut(6).unwrap().set_rotation_clamped(1.75);
    sita.bone_mut(7).unwrap().set_rotation_clamped(-1.68);

    let mut dada = preset_dada(3, Vec2f::new(315.0, 56.0));
    dada.flip_x = true;
    dada.scale = 0.90;
    dada.expression = Expression::Happy;
    dada.bone_mut(4).unwrap().set_rotation_clamped(-2.78);
    dada.bone_mut(5).unwrap().set_rotation_clamped(0.45);
    dada.bone_mut(6).unwrap().set_rotation_clamped(2.68);
    dada.bone_mut(7).unwrap().set_rotation_clamped(-0.62);

    base_scene.characters = vec![ramesh.clone(), sita.clone(), dada.clone()];

    // Shot 1: Wide establishing view with rising steam, flickering fire, talking shopkeeper & surprised reaction!
    let mut ramesh_clip1 = demo_talk_clip(&ramesh);
    ramesh_clip1.duration = 2.8;
    // Keep left arm gently bent during talk
    for kf in &mut ramesh_clip1.keyframes {
        kf.bone_rotations.insert(4, -2.72);
        kf.bone_rotations.insert(5, 0.55);
    }
    ramesh_clip1.mouth_events = generate_text_lipsync(
        "Aaiye aaiye! Jungle Dhaba ka garam khana!",
        0.1,
        2.5,
    );

    let mut sita_clip1 = AnimationClip::new("Sita React", 2.8);
    let mut sita_p1 = sita.clone();
    sita_p1.mouth_shape = MouthShape::Round;
    let mut sita_p2 = sita_p1.clone();
    sita_p2.bone_mut(3).unwrap().set_rotation_clamped(0.06);
    sita_p2.root_position.y = sita.rest_root_position.y - 3.0; // subtle breathing!
    sita_p2.blinking = true;
    sita_clip1.upsert_keyframe(Keyframe::capture(&sita_p1, 0.0, Easing::Smooth));
    sita_clip1.upsert_keyframe(Keyframe::capture(&sita_p2, 1.35, Easing::Smooth));
    sita_clip1.upsert_keyframe(Keyframe::capture(&sita_p1, 2.8, Easing::Smooth));

    // Gentle breathing + nod for Dada ji
    let mut dada_clip1 = AnimationClip::new("Dada Idle", 2.8);
    let mut dada_p2 = dada.clone();
    dada_p2.root_position.y = dada.rest_root_position.y - 2.5;
    dada_p2.bone_mut(3).unwrap().set_rotation_clamped(0.07);
    dada_clip1.upsert_keyframe(Keyframe::capture(&dada, 0.0, Easing::Smooth));
    dada_clip1.upsert_keyframe(Keyframe::capture(&dada_p2, 1.4, Easing::Smooth));
    dada_clip1.upsert_keyframe(Keyframe::capture(&dada, 2.8, Easing::Smooth));

    let mut shot1_clips = BTreeMap::new();
    shot1_clips.insert(1, ramesh_clip1);
    shot1_clips.insert(2, sita_clip1);
    shot1_clips.insert(3, dada_clip1);

    let shot1 = StoryShot {
        name: "Establishing Jungle Dhaba".into(),
        duration: 2.8,
        scene: base_scene.clone(),
        character_clips: shot1_clips,
        camera_start: Camera2D {
            position: Vec2f::new(0.0, -4.0),
            zoom: 0.96,
        },
        camera_end: Camera2D {
            position: Vec2f::new(-35.0, -10.0),
            zoom: 1.12,
        },
        fade_in: 0.35,
        fade_out: 0.25,
        subtitle: Some("आइए आइए! जंगल ढाबा का गरम खाना!".into()),
    };

    // Shot 2: Reaction close-up on Ramesh & Sita smiling happily
    let mut scene2 = base_scene;
    scene2.characters[1].expression = Expression::Happy;
    scene2.characters[1].bone_mut(6).unwrap().set_rotation_clamped(2.45);
    scene2.characters[1].bone_mut(7).unwrap().set_rotation_clamped(-0.55);
    let mut ramesh_clip2 = demo_talk_clip(&ramesh);
    ramesh_clip2.duration = 2.2;
    for kf in &mut ramesh_clip2.keyframes {
        kf.bone_rotations.insert(4, -2.72);
        kf.bone_rotations.insert(5, 0.55);
    }
    ramesh_clip2.mouth_events = generate_text_lipsync("Swad aisa ki yaad rahe!", 0.1, 1.9);
    let mut shot2_clips = BTreeMap::new();
    shot2_clips.insert(1, ramesh_clip2);

    let shot2 = StoryShot {
        name: "Close-up Reaction".into(),
        duration: 2.2,
        scene: scene2,
        character_clips: shot2_clips,
        camera_start: Camera2D {
            position: Vec2f::new(55.0, -28.0),
            zoom: 1.24,
        },
        camera_end: Camera2D {
            position: Vec2f::new(75.0, -32.0),
            zoom: 1.32,
        },
        fade_in: 0.25,
        fade_out: 0.35,
        subtitle: Some("स्वाद ऐसा कि याद रहे!".into()),
    };

    StoryFile {
        version: 1,
        title: "Jungle Dhaba".into(),
        subtitle_font_path: None,
        shots: vec![shot1, shot2],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jungle_dhaba_story_serializes_and_has_multiple_shots() {
        let story = demo_jungle_dhaba_story();
        assert_eq!(story.shots.len(), 2);
        assert!(story.total_duration() >= 4.0);
        assert!(story.shots[0].subtitle.is_some());
        assert!(story.shots[1].subtitle.is_some());
        let json = serde_json::to_string(&story).expect("serialize story");
        let back: StoryFile = serde_json::from_str(&json).expect("deserialize story");
        assert_eq!(back.title, "Jungle Dhaba");
        assert_eq!(back.shots[0].scene.characters.len(), 3);
        assert_eq!(back.shots[0].subtitle, story.shots[0].subtitle);
        assert_eq!(back.subtitle_font_path, None);
    }

    #[test]
    fn subtitle_filters_skip_when_font_missing_and_escape_special_chars() {
        let mut story = demo_jungle_dhaba_story();
        // No font path -> skipped cleanly cross-platform
        story.subtitle_font_path = None;
        assert!(build_subtitle_filters(&story, 720).is_empty());

        // Non-existent font path -> skipped cleanly
        story.subtitle_font_path = Some("/nonexistent/font_12345.ttf".into());
        assert!(build_subtitle_filters(&story, 720).is_empty());

        // Escaping test for drawtext special characters
        let escaped = escape_drawtext("It's 100%: C:\\dir\nline2");
        assert_eq!(escaped, "It\\'s 100\\%\\: C\\:\\\\dir line2");

        // Valid existing file path -> generates per-shot enabled filters
        let tmp_font = std::env::temp_dir().join("cm_fake_font_test.ttf");
        std::fs::write(&tmp_font, b"stub").unwrap();
        story.subtitle_font_path = Some(tmp_font.to_string_lossy().into_owned());
        story.shots[0].subtitle = Some("Hello: 50%".into());
        let filters = build_subtitle_filters(&story, 720);
        let _ = std::fs::remove_file(&tmp_font);

        assert_eq!(filters.len(), 2);
        assert!(filters[0].contains("Hello\\: 50\\%"));
        assert!(filters[0].contains("enable='between(t,0.000,2.800)'"));
        assert!(filters[1].contains("enable='between(t,2.800,5.000)'"));
    }
}
