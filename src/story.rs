use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::anim::{AnimationClip, Easing};
use crate::export::{
    apply_character_clips, apply_fade, default_worker_count, render_frame_into, Canvas,
    ExportConfig,
};
use crate::model::{Camera2D, Scene};
use crate::sprites::ImageCache;

/// A single shot in a multi-scene 2D cartoon story.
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

/// Exports a full multi-shot story in parallel using `std::thread::scope`, shared `Arc<ImageCache>`,
/// and reusable per-worker `Canvas` buffers, piping frames in exact order straight into `ffmpeg`.
pub fn export_story_mp4(
    story: &StoryFile,
    output_path: &Path,
    config: &ExportConfig,
) -> Result<usize, String> {
    let w = config.width.max(160) & !1;
    let h = config.height.max(160) & !1;
    let fps = config.fps.clamp(1, 60);

    // Preload ALL unique images across ALL shots once into an immutable Arc<ImageCache>.
    let mut raw_cache = ImageCache::default();
    for shot in &story.shots {
        raw_cache.preload_scene(&shot.scene);
    }
    let cache = Arc::new(raw_cache);

    let vf_parts = build_subtitle_filters(story, h);

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y", "-f", "rawvideo", "-vcodec", "rawvideo", "-pix_fmt", "rgba",
        "-s", &format!("{w}x{h}"), "-r", &fps.to_string(), "-i", "-",
    ]);
    if !vf_parts.is_empty() {
        cmd.args(["-vf", &vf_parts.join(",")]);
    }
    cmd.args([
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "veryfast", "-crf", "20", "-movflags", "+faststart",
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

    let workers = default_worker_count();
    let mut canvases: Vec<Canvas> = (0..workers).map(|_| Canvas::new(w, h)).collect();
    let mut total_written = 0usize;
    let mut global_time = 0.0_f32;

    for shot in &story.shots {
        let dur = shot.duration.max(0.2);
        let frames = ((dur * fps as f32).ceil() as usize).max(1);
        let mut batch_start = 0usize;

        while batch_start < frames {
            let batch_len = (frames - batch_start).min(workers);
            let active_canvases = &mut canvases[..batch_len];
            let cache_ref = Arc::clone(&cache);

            // Render `batch_len` consecutive frames in parallel, reusing each worker's Canvas buffer!
            std::thread::scope(|s| {
                for (offset, canvas) in active_canvases.iter_mut().enumerate() {
                    let frame_idx = batch_start + offset;
                    let local_t = (frame_idx as f32 / fps as f32).min(dur);
                    let frac = Easing::Smooth.apply((local_t / dur).clamp(0.0, 1.0));
                    let gtime = global_time + local_t;
                    let c_ref = &cache_ref;

                    s.spawn(move || {
                        let mut frame_scene = shot.scene.clone();
                        frame_scene.camera.position.x = lerp(shot.camera_start.position.x, shot.camera_end.position.x, frac);
                        frame_scene.camera.position.y = lerp(shot.camera_start.position.y, shot.camera_end.position.y, frac);
                        frame_scene.camera.zoom = lerp(shot.camera_start.zoom, shot.camera_end.zoom, frac).max(0.25);

                        apply_character_clips(&mut frame_scene, &shot.character_clips, local_t);
                        render_frame_into(canvas, &frame_scene, gtime, c_ref);

                        let mut brightness = 1.0_f32;
                        if shot.fade_in > 0.01 && local_t < shot.fade_in {
                            brightness = brightness.min((local_t / shot.fade_in).clamp(0.0, 1.0));
                        }
                        if shot.fade_out > 0.01 && dur - local_t < shot.fade_out {
                            brightness = brightness.min(((dur - local_t) / shot.fade_out).clamp(0.0, 1.0));
                        }
                        apply_fade(canvas.as_bytes_mut(), brightness);
                    });
                }
            });

            // Pipe rendered frames in exact sequential order!
            for canvas in active_canvases.iter() {
                stdin
                    .write_all(canvas.as_bytes())
                    .map_err(|e| format!("Failed writing frame {total_written} to ffmpeg: {e}"))?;
                total_written += 1;
            }
            batch_start += batch_len;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::demo_jungle_dhaba_story;

    #[test]
    fn subtitle_filters_skip_when_font_missing_and_escape_special_chars() {
        let mut story = demo_jungle_dhaba_story();
        story.subtitle_font_path = None;
        assert!(build_subtitle_filters(&story, 720).is_empty());

        story.subtitle_font_path = Some("/nonexistent/font_12345.ttf".into());
        assert!(build_subtitle_filters(&story, 720).is_empty());

        let escaped = escape_drawtext("It's 100%: C:\\dir\nline2");
        assert_eq!(escaped, "It\\'s 100\\%\\: C\\:\\\\dir line2");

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
