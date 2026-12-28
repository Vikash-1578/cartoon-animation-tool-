use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::anim::{AnimationClip, Easing};
use crate::assets::validate_story_assets;
use crate::audio::{
    build_audio_filter_complex, collect_story_audio_tracks, AudioDurationPolicy, AudioTrack,
    ResolvedAudioTrack,
};
use crate::draw_list::DrawViewport;
use crate::export::{
    apply_character_clips, apply_fade, default_worker_count, preload_scene_bubble_sprites,
    render_frame_into_vp, resolve_target_duration, spawn_stderr_drain, Canvas, ExportConfig,
    ExportOptions, TempTextFiles, VerifiedExport,
};
use crate::export_verify::{
    check_ffmpeg_available, check_ffprobe_available, cumulative_shot_frames, exact_frame_count,
    promote_temp_file, temp_sibling_path, verify_mp4_output,
};
use crate::model::{Camera2D, Scene};
use crate::sprites::ImageCache;
use crate::unicode_text::{
    contains_unicode_text, escape_ffmpeg_path, resolve_and_validate_font, TextSpriteCache,
};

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
    /// Optional subtitle text displayed during this shot when a Unicode font is configured.
    #[serde(default)]
    pub subtitle: Option<String>,
    /// Optional shot-level audio tracks (relative offsets start at shot start).
    #[serde(default)]
    pub audio_tracks: Vec<AudioTrack>,
}

/// Complete multi-shot cartoon story project (lightweight JSON, zero heavy assets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoryFile {
    pub version: u32,
    pub title: String,
    /// Optional path to a `.ttf` / `.otf` / `.ttc` font file for FFmpeg subtitle rendering.
    #[serde(default)]
    pub subtitle_font_path: Option<String>,
    /// Optional story-level audio tracks (music, narration, ambience) spanning the whole story.
    #[serde(default)]
    pub audio_tracks: Vec<AudioTrack>,
    /// Duration synchronization policy for story audio.
    #[serde(default)]
    pub audio_duration_policy: AudioDurationPolicy,
    pub shots: Vec<StoryShot>,
}

impl StoryFile {
    pub fn total_duration(&self) -> f32 {
        self.shots.iter().map(|s| s.duration.max(0.2)).sum()
    }
}

/// Escapes a string safely for FFmpeg `drawtext` filter option values.
#[allow(dead_code)]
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
#[allow(dead_code)]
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
        if let Some(sub) = shot
            .subtitle
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let text_escaped = escape_drawtext(sub);
            filters.push(format!(
                "drawtext=fontfile='{font_escaped}':text='{text_escaped}':fontcolor=white:fontsize={font_size}:borderw=3:bordercolor=black@0.75:box=1:boxcolor=black@0.38:boxborderw=10:x=(w-text_w)/2:y=h-th-24:enable='between(t,{t_start:.3},{t_end:.3})'"
            ));
        }
        t_start = t_end;
    }

    filters
}

/// Builds subtitle `drawtext` filters using temporary UTF-8 `textfile=` files for exact Devanagari shaping.
fn build_subtitle_textfile_filters(
    story: &StoryFile,
    shot_ranges: &[(usize, usize)],
    fps: u32,
    height: u32,
    font_path: &Path,
    temp_files: &mut TempTextFiles,
) -> Result<Vec<String>, String> {
    let font_escaped = escape_ffmpeg_path(font_path);
    let font_size = (height / 24).max(18);
    let mut filters = Vec::new();

    for (idx, (shot, &(start_f, count_f))) in story.shots.iter().zip(shot_ranges.iter()).enumerate()
    {
        if let Some(sub) = shot
            .subtitle
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let t_start = start_f as f32 / fps as f32;
            let t_end = (start_f + count_f) as f32 / fps as f32;
            let txt_path = temp_files.create(sub, &format!("sub{idx}"))?;
            let txt_esc = escape_ffmpeg_path(&txt_path);
            filters.push(format!(
                "drawtext=fontfile='{font_escaped}':textfile='{txt_esc}':fontcolor=white:fontsize={font_size}:borderw=3:bordercolor=black@0.75:box=1:boxcolor=black@0.38:boxborderw=10:x=(w-text_w)/2:y=h-th-24:enable='between(t,{t_start:.3},{t_end:.3})'"
            ));
        }
    }

    Ok(filters)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Exports a multi-shot story with default verified options (backwards-compatible wrapper).
#[allow(dead_code)]
pub fn export_story_mp4(
    story: &StoryFile,
    output_path: &Path,
    config: &ExportConfig,
) -> Result<usize, String> {
    let verified =
        export_story_mp4_verified(story, output_path, config, &ExportOptions::default())?;
    Ok(verified.frames)
}

/// Production multi-shot story exporter with:
/// - Exact cumulative frame-boundary conversion (fixes 121-vs-120 frame drift!)
/// - Unified audio collector covering global, nested `shot.scene.audio_tracks`, `shot.audio_tracks`, and clips
/// - Shared `AudioDurationPolicy` (`PadToTimeline` / `ExtendToAudio` / `Silent`) identical to single-project export
/// - Dynamic cached transparent Unicode/Hindi speech-bubble sprites (locked pixel-exact to moving bubbles!)
/// - Strict pre-flight asset + font validation (no silent fallback on explicit missing `--unicode-font`)
/// - Stderr drain thread + atomic temp promotion + FFprobe post-export verification
pub fn export_story_mp4_verified(
    story: &StoryFile,
    output_path: &Path,
    config: &ExportConfig,
    options: &ExportOptions,
) -> Result<VerifiedExport, String> {
    let started = Instant::now();
    check_ffmpeg_available()?;
    check_ffprobe_available()?;

    if story.shots.is_empty() {
        return Err("Story has zero shots; nothing to export.".into());
    }

    let w = config.width.max(160) & !1;
    let h = config.height.max(160) & !1;
    let fps = config.fps.clamp(1, 60);

    // 1. Validate ALL assets (including nested `shot.scene.audio_tracks` & `subtitle_font_path`)
    let asset_report = validate_story_assets(story, options.project_dir.as_deref());
    if asset_report.has_blocking_errors() && !options.allow_missing_assets {
        return Err(format!(
            "Story export blocked by missing/invalid assets:\n{}",
            asset_report.summary()
        ));
    }

    // 2. Compute exact cumulative frame counts across shots (fixes 2.8+2.2@24fps = 121 bug!)
    let durations: Vec<f32> = story.shots.iter().map(|s| s.duration.max(0.2)).collect();
    let mut shot_ranges = cumulative_shot_frames(&durations, fps);
    let anim_total_frames: usize = shot_ranges.iter().map(|&(_, c)| c).sum();
    let anim_total_dur = anim_total_frames as f32 / fps as f32;

    // 3. Collect ALL audio tracks across global story + nested scene + shot + character clips
    let policy = options
        .audio_policy_override
        .unwrap_or(story.audio_duration_policy);
    let all_audio: Vec<ResolvedAudioTrack> = if policy == AudioDurationPolicy::Silent {
        Vec::new()
    } else {
        collect_story_audio_tracks(story, &shot_ranges, fps, options.project_dir.as_deref())
            .into_iter()
            .filter(|t| t.path.exists())
            .collect()
    };

    // Apply shared duration policy consistently with single-project export!
    let target_duration = resolve_target_duration(anim_total_dur, &all_audio, policy);
    let total_frames = exact_frame_count(target_duration, fps);
    if total_frames > anim_total_frames {
        let extra = total_frames - anim_total_frames;
        if let Some(last_range) = shot_ranges.last_mut() {
            last_range.1 += extra;
        }
    }
    let exact_total_dur = total_frames as f64 / fps as f64;

    // 4. Strictly validate font BEFORE spawning FFmpeg (never silently fall back on explicit override!)
    let has_any_bubbles = story.shots.iter().any(|s| {
        s.scene
            .characters
            .iter()
            .any(|c| c.show_bubble && !c.speech_text.trim().is_empty())
    });
    let has_unicode_bubble = story.shots.iter().any(|s| {
        s.scene
            .characters
            .iter()
            .any(|c| c.show_bubble && contains_unicode_text(&c.speech_text))
    });
    let has_subtitles = story.shots.iter().any(|s| {
        s.subtitle
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .is_some()
    });
    let configured_font = story.subtitle_font_path.as_deref();
    let validated_font = resolve_and_validate_font(
        options.unicode_font_override.as_deref(),
        configured_font,
        options.project_dir.as_deref(),
        has_unicode_bubble,
    )?;

    // Pre-rasterize EVERY unique speech bubble across all shots ONCE into an immutable Arc<TextSpriteCache>
    let mut raw_text_cache = TextSpriteCache::default();
    let use_text_sprites = if has_any_bubbles {
        if let Some(ref font) = validated_font {
            for shot in &story.shots {
                let mut frame_scene = shot.scene.clone();
                frame_scene.camera = shot.camera_start.clone();
                let vp_s = match options.framing_override {
                    Some(mode) => DrawViewport::for_export_with_mode(&frame_scene, w, h, mode),
                    None => DrawViewport::for_export(&frame_scene, w, h),
                };
                preload_scene_bubble_sprites(&frame_scene, &vp_s, font, &mut raw_text_cache)?;
                let mut frame_end = shot.scene.clone();
                frame_end.camera = shot.camera_end.clone();
                let vp_e = match options.framing_override {
                    Some(mode) => DrawViewport::for_export_with_mode(&frame_end, w, h, mode),
                    None => DrawViewport::for_export(&frame_end, w, h),
                };
                preload_scene_bubble_sprites(&frame_end, &vp_e, font, &mut raw_text_cache)?;
            }
            true
        } else {
            false
        }
    } else {
        false
    };
    let text_cache = Arc::new(raw_text_cache);

    // 5. Subtitle filters (bottom-anchored static text, burned ONLY when subtitle_font_path or explicit override provided)
    let mut temp_texts = TempTextFiles::new();
    let vf_parts = if has_subtitles
        && (story.subtitle_font_path.is_some() || options.unicode_font_override.is_some())
    {
        if let Some(ref fp) = validated_font {
            build_subtitle_textfile_filters(story, &shot_ranges, fps, h, fp, &mut temp_texts)?
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // 6. Preload ALL unique images across ALL shots once into an immutable Arc<ImageCache>
    let mut raw_cache = ImageCache::default();
    for shot in &story.shots {
        raw_cache.preload_scene_from(&shot.scene, options.project_dir.as_deref());
    }
    let cache = Arc::new(raw_cache);

    // 7. Build FFmpeg command targeting an owned sibling temp file
    let temp_out = temp_sibling_path(output_path, "story");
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
    for tr in &all_audio {
        cmd.arg("-i").arg(&tr.path);
    }

    let mut fc_parts = Vec::new();
    let video_out_label = if !vf_parts.is_empty() {
        fc_parts.push(format!("[0:v]{}[vout]", vf_parts.join(",")));
        Some("[vout]")
    } else {
        None
    };
    let audio_filter = build_audio_filter_complex(&all_audio, 1, exact_total_dur as f32);
    if let Some(ref af) = audio_filter {
        fc_parts.push(af.clone());
    }

    if !fc_parts.is_empty() {
        cmd.args(["-filter_complex", &fc_parts.join(";")]);
        cmd.args(["-map", video_out_label.unwrap_or("0:v")]);
        if audio_filter.is_some() {
            cmd.args(["-map", "[aout]"]);
        }
    }
    if audio_filter.is_some() {
        cmd.args(["-c:a", "aac", "-b:a", "192k", "-ar", "44100", "-ac", "2"]);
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
        "-frames:v",
        &total_frames.to_string(),
        "-movflags",
        "+faststart",
    ]);
    cmd.arg(&temp_out);

    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start ffmpeg: {e}"))?;

    let stderr_handle = child.stderr.take().map(spawn_stderr_drain);
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Could not open ffmpeg stdin".to_string())?;

    let workers = default_worker_count();
    let mut canvases: Vec<Canvas> = (0..workers).map(|_| Canvas::new(w, h)).collect();
    let mut total_written = 0usize;
    let mut write_err: Option<String> = None;

    for (shot_idx, (shot, &(shot_start_frame, frames))) in
        story.shots.iter().zip(shot_ranges.iter()).enumerate()
    {
        let dur = shot.duration.max(0.2);
        let orig_frames = ((shot_ranges[shot_idx].1).min(exact_frame_count(dur, fps))).max(1);
        let shot_start_sec = shot_start_frame as f32 / fps as f32;
        let mut batch_start = 0usize;

        while batch_start < frames {
            if let Some(ref cancel) = options.cancel {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    drop(stdin);
                    let _ = child.wait();
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    let _ = std::fs::remove_file(&temp_out);
                    return Err("Story export cancelled by user.".into());
                }
            }

            let batch_len = (frames - batch_start).min(workers);
            let active_canvases = &mut canvases[..batch_len];
            let cache_ref = Arc::clone(&cache);
            let tcache_ref = Arc::clone(&text_cache);
            let framing_override = options.framing_override;
            let draw_bmp = !use_text_sprites;

            std::thread::scope(|s| {
                for (offset, canvas) in active_canvases.iter_mut().enumerate() {
                    let frame_idx = batch_start + offset;
                    // When ExtendToAudio holds the final shot past its authored duration,
                    // clamp `local_t` and `frac` cleanly to hold the last valid animation frame!
                    let clamped_idx = frame_idx.min(orig_frames.saturating_sub(1));
                    let local_t = ((clamped_idx as f32) / fps as f32).min(dur);
                    let frac = if orig_frames > 1 {
                        Easing::Smooth
                            .apply((clamped_idx as f32 / (orig_frames - 1) as f32).clamp(0.0, 1.0))
                    } else {
                        1.0
                    };
                    let gtime = shot_start_sec + ((frame_idx as f32) / fps as f32);
                    let c_ref = &cache_ref;
                    let tc_ref = if use_text_sprites {
                        Some(tcache_ref.as_ref())
                    } else {
                        None
                    };

                    s.spawn(move || {
                        let mut frame_scene = shot.scene.clone();
                        frame_scene.camera.position.x = lerp(
                            shot.camera_start.position.x,
                            shot.camera_end.position.x,
                            frac,
                        );
                        frame_scene.camera.position.y = lerp(
                            shot.camera_start.position.y,
                            shot.camera_end.position.y,
                            frac,
                        );
                        frame_scene.camera.zoom =
                            lerp(shot.camera_start.zoom, shot.camera_end.zoom, frac).max(0.25);

                        apply_character_clips(&mut frame_scene, &shot.character_clips, local_t);
                        let vp = match framing_override {
                            Some(mode) => {
                                DrawViewport::for_export_with_mode(&frame_scene, w, h, mode)
                            }
                            None => DrawViewport::for_export(&frame_scene, w, h),
                        };
                        render_frame_into_vp(
                            canvas,
                            &frame_scene,
                            gtime,
                            c_ref,
                            &vp,
                            tc_ref,
                            draw_bmp,
                        );

                        let mut brightness = 1.0_f32;
                        if shot.fade_in > 0.01 && local_t < shot.fade_in {
                            brightness = brightness.min((local_t / shot.fade_in).clamp(0.0, 1.0));
                        }
                        if frame_idx < orig_frames
                            && shot.fade_out > 0.01
                            && dur - local_t < shot.fade_out
                        {
                            brightness =
                                brightness.min(((dur - local_t) / shot.fade_out).clamp(0.0, 1.0));
                        }
                        apply_fade(canvas.as_bytes_mut(), brightness);
                    });
                }
            });

            for canvas in active_canvases.iter() {
                if let Err(e) = stdin.write_all(canvas.as_bytes()) {
                    write_err = Some(format!(
                        "Failed writing frame {total_written}/{total_frames} to ffmpeg: {e}"
                    ));
                    break;
                }
                total_written += 1;
            }
            if write_err.is_some() {
                break;
            }
            batch_start += batch_len;
        }
        if write_err.is_some() {
            break;
        }
    }

    drop(stdin);
    let status = child
        .wait()
        .map_err(|e| format!("Failed waiting for ffmpeg: {e}"))?;
    let stderr_text = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if let Some(we) = write_err {
        let _ = std::fs::remove_file(&temp_out);
        let tail: String = stderr_text
            .lines()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(if tail.is_empty() {
            we
        } else {
            format!("{we} (ffmpeg: {tail})")
        });
    }
    if !status.success() {
        let _ = std::fs::remove_file(&temp_out);
        let tail: String = stderr_text
            .lines()
            .rev()
            .take(5)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(format!("ffmpeg exited with {status}: {tail}"));
    }

    // 8. Post-export verification via FFprobe before promoting temp -> output_path
    let verification =
        match verify_mp4_output(&temp_out, w, h, fps, total_frames, audio_filter.is_some()) {
            Ok(v) => v,
            Err(e) => {
                let _ = std::fs::remove_file(&temp_out);
                return Err(format!("Story post-export verification failed: {e}"));
            }
        };
    if !verification.passed {
        let _ = std::fs::remove_file(&temp_out);
        return Err(format!(
            "Story export failed verification:\n  {}",
            verification.errors.join("\n  ")
        ));
    }

    if let Err(e) = promote_temp_file(&temp_out, output_path) {
        let _ = std::fs::remove_file(&temp_out);
        return Err(e);
    }

    Ok(VerifiedExport {
        frames: total_written,
        verification,
        asset_report,
        elapsed_ms: started.elapsed().as_millis(),
    })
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
