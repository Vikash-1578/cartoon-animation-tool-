use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Creates a unique sibling temporary path in the same directory as `target`
/// so promotion via `std::fs::rename` is atomic on the same filesystem.
pub fn temp_sibling_path(target: &Path, tag: &str) -> PathBuf {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("tmp");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(".{stem}.{tag}.{pid}.{nanos}.{seq}.{ext}"))
}

/// Checks whether `ffmpeg` is available and supports `libx264` encoding.
pub fn check_ffmpeg_available() -> Result<String, String> {
    let out = Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map_err(|e| format!("ffmpeg not found on PATH: {e}"))?;
    if !out.status.success() {
        return Err("ffmpeg returned non-zero status on -version.".into());
    }
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .to_string();
    Ok(first)
}

/// Checks whether `ffprobe` is available for post-export verification.
pub fn check_ffprobe_available() -> Result<(), String> {
    let out = Command::new("ffprobe")
        .arg("-version")
        .output()
        .map_err(|e| format!("ffprobe not found on PATH: {e}"))?;
    if !out.status.success() {
        return Err("ffprobe returned non-zero status on -version.".into());
    }
    Ok(())
}

/// Probes an audio file's duration in seconds using `ffprobe`.
pub fn probe_audio_duration(path: &Path) -> Result<f32, String> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path)
        .output()
        .map_err(|e| format!("Could not run ffprobe: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    let dur: f32 = txt
        .trim()
        .parse()
        .map_err(|_| format!("Invalid audio duration from ffprobe: '{}'", txt.trim()))?;
    if !dur.is_finite() || dur <= 0.0 {
        return Err(format!("Audio reported non-positive duration: {dur}"));
    }
    Ok(dur)
}

/// Converts a sequence of shot durations into exact cumulative `(start_frame, frame_count)`
/// ranges at `fps`, eliminating per-shot `.ceil()` accumulation drift!
///
/// Example: `[2.8, 2.2]` at 24 FPS → `cum = [2.8, 5.0]` → `[(0, 67), (67, 53)]` → **total = 120**.
pub fn cumulative_shot_frames(durations: &[f32], fps: u32) -> Vec<(usize, usize)> {
    let fps_f = fps.max(1) as f64;
    let mut out = Vec::with_capacity(durations.len());
    let mut cum_sec = 0.0_f64;
    let mut prev_frame = 0usize;

    for &raw_dur in durations {
        let dur = (raw_dur as f64).max(0.0);
        cum_sec += dur;
        let end_frame = (cum_sec * fps_f).round().max(prev_frame as f64 + 1.0) as usize;
        let count = end_frame - prev_frame;
        out.push((prev_frame, count));
        prev_frame = end_frame;
    }

    out
}

/// Computes exact total frame count for a single timeline duration at `fps`.
pub fn exact_frame_count(duration_sec: f32, fps: u32) -> usize {
    ((duration_sec.max(0.0) as f64 * fps.max(1) as f64).round() as usize).max(1)
}

/// Expected vs actual output properties verified via `ffprobe` after every MP4 export.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportVerification {
    pub expected_width: u32,
    pub expected_height: u32,
    pub expected_fps: u32,
    pub expected_frames: usize,
    pub expected_duration_sec: f64,
    pub expect_audio: bool,

    pub actual_width: u32,
    pub actual_height: u32,
    pub actual_fps: String,
    pub actual_codec: String,
    pub actual_pix_fmt: String,
    pub actual_frames: usize,
    pub actual_duration_sec: f64,
    pub has_audio: bool,
    pub audio_duration_sec: Option<f64>,
    pub passed: bool,
    pub errors: Vec<String>,
}

/// Verifies an encoded MP4 file with `ffprobe` (counting decoded video frames,
/// checking resolution, FPS, codec, pixel format, duration, and audio stream presence).
pub fn verify_mp4_output(
    path: &Path,
    expected_width: u32,
    expected_height: u32,
    expected_fps: u32,
    expected_frames: usize,
    expect_audio: bool,
) -> Result<ExportVerification, String> {
    let expected_duration_sec = expected_frames as f64 / expected_fps.max(1) as f64;
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-show_entries",
            "stream=codec_type,codec_name,pix_fmt,width,height,r_frame_rate,duration,nb_read_frames",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .map_err(|e| format!("Failed to run ffprobe for verification: {e}"))?;

    if !out.status.success() {
        return Err(format!(
            "ffprobe verification failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let val: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Failed parsing ffprobe JSON: {e}"))?;

    let streams = val
        .get("streams")
        .and_then(|s| s.as_array())
        .ok_or_else(|| "ffprobe returned no streams array.".to_string())?;

    let video = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(|t| t.as_str()) == Some("video"));
    let audio = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(|t| t.as_str()) == Some("audio"));

    let mut errors = Vec::new();
    let Some(v) = video else {
        return Err("Output MP4 contains no video stream.".into());
    };

    let actual_width = v.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let actual_height = v.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let actual_fps = v
        .get("r_frame_rate")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let actual_codec = v
        .get("codec_name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let actual_pix_fmt = v
        .get("pix_fmt")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let actual_frames: usize = v
        .get("nb_read_frames")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let actual_duration_sec: f64 = v
        .get("duration")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);

    let has_audio = audio.is_some();
    let audio_duration_sec = audio
        .and_then(|a| a.get("duration"))
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse::<f64>().ok());

    if actual_width != expected_width || actual_height != expected_height {
        errors.push(format!(
            "Resolution mismatch: expected {expected_width}x{expected_height}, got {actual_width}x{actual_height}"
        ));
    }
    if actual_codec != "h264" {
        errors.push(format!("Expected codec h264, got '{actual_codec}'"));
    }
    if actual_pix_fmt != "yuv420p" {
        errors.push(format!("Expected pix_fmt yuv420p, got '{actual_pix_fmt}'"));
    }
    let expected_rate = format!("{expected_fps}/1");
    if actual_fps != expected_rate {
        errors.push(format!(
            "FPS mismatch: expected '{expected_rate}', got '{actual_fps}'"
        ));
    }
    if actual_frames != expected_frames {
        errors.push(format!(
            "Frame count mismatch: expected {expected_frames}, got {actual_frames}"
        ));
    }
    let dur_tol = (1.0 / expected_fps.max(1) as f64) + 0.02;
    if (actual_duration_sec - expected_duration_sec).abs() > dur_tol {
        errors.push(format!(
            "Video duration mismatch: expected {expected_duration_sec:.3}s, got {actual_duration_sec:.3}s"
        ));
    }
    if expect_audio && !has_audio {
        errors.push("Expected an audio stream, but output has none.".into());
    }
    if !expect_audio && has_audio {
        errors.push(
            "Expected silent output, but output unexpectedly contains an audio stream.".into(),
        );
    }
    if expect_audio {
        if let Some(adur) = audio_duration_sec {
            // Allow AAC priming/frame padding (~0.1s) tolerance
            if (adur - expected_duration_sec).abs() > 0.12 {
                errors.push(format!(
                    "Audio duration mismatch: expected ~{expected_duration_sec:.3}s, got {adur:.3}s"
                ));
            }
        }
    }

    let passed = errors.is_empty();
    Ok(ExportVerification {
        expected_width,
        expected_height,
        expected_fps,
        expected_frames,
        expected_duration_sec,
        expect_audio,
        actual_width,
        actual_height,
        actual_fps,
        actual_codec,
        actual_pix_fmt,
        actual_frames,
        actual_duration_sec,
        has_audio,
        audio_duration_sec,
        passed,
        errors,
    })
}

/// Atomically replaces `target` with `temp` on Windows & Unix while preserving `target` on failure.
pub fn promote_temp_file(temp: &Path, target: &Path) -> Result<(), String> {
    if target.is_dir() {
        return Err(format!(
            "Refusing to replace directory '{}' with a file.",
            target.display()
        ));
    }
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create output folder {}: {e}", parent.display()))?;
        }
    }
    // On Windows, `rename` fails if destination exists; swap safely with a backup copy!
    #[cfg(windows)]
    {
        if target.exists() {
            let old_backup = temp_sibling_path(target, "prev");
            std::fs::rename(target, &old_backup)
                .map_err(|e| format!("Could not stage existing output for replacement: {e}"))?;
            match std::fs::rename(temp, target) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&old_backup);
                    Ok(())
                }
                Err(e) => {
                    let _ = std::fs::rename(&old_backup, target);
                    Err(format!("Failed promoting new output file: {e}"))
                }
            }
        } else {
            std::fs::rename(temp, target)
                .map_err(|e| format!("Failed promoting new output file: {e}"))
        }
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(temp, target).map_err(|e| format!("Failed promoting new output file: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_shot_frames_eliminates_per_shot_rounding_drift() {
        // Jungle Dhaba bug regression: 2.8 + 2.2 @ 24 FPS used to give 68 + 53 = 121!
        let shots = cumulative_shot_frames(&[2.8, 2.2], 24);
        assert_eq!(shots, vec![(0, 67), (67, 53)]);
        let total: usize = shots.iter().map(|&(_, c)| c).sum();
        assert_eq!(total, 120);

        // Fractional sequence: 1/3 + 1/3 + 1/3 @ 30 FPS == 30 frames
        let thirds = cumulative_shot_frames(&[0.3333, 0.3333, 0.3334], 30);
        let t_total: usize = thirds.iter().map(|&(_, c)| c).sum();
        assert_eq!(t_total, 30);

        // Long sequence: 100 shots of 0.37s = 37.0s @ 24 FPS == 888 frames
        let many: Vec<f32> = vec![0.37; 100];
        let m_shots = cumulative_shot_frames(&many, 24);
        let m_total: usize = m_shots.iter().map(|&(_, c)| c).sum();
        assert_eq!(m_total, 888);

        assert_eq!(exact_frame_count(3.0, 24), 72);
        assert_eq!(exact_frame_count(5.0, 30), 150);
    }

    #[test]
    fn promote_temp_file_replaces_existing_and_preserves_on_missing_temp() {
        let dir = std::env::temp_dir().join("cm_promote_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("out.mp4");
        std::fs::write(&target, b"OLD_VALID").unwrap();

        // Missing temp must leave OLD_VALID untouched
        let missing = dir.join("missing.tmp");
        assert!(promote_temp_file(&missing, &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"OLD_VALID");

        // Valid temp replaces cleanly
        let good = dir.join("good.tmp");
        std::fs::write(&good, b"NEW_VERIFIED").unwrap();
        promote_temp_file(&good, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"NEW_VERIFIED");
        assert!(!good.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
