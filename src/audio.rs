use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::anim::AnimationClip;
use crate::assets::resolve_asset_path;

fn default_one_f32() -> f32 {
    1.0
}

/// Duration synchronization policy between animation timeline and mixed audio tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AudioDurationPolicy {
    /// Animation timeline always decides final video duration:
    /// short audio is padded with silence; long audio is trimmed cleanly.
    #[default]
    PadToTimeline,
    /// Extend output video duration to the longest active audio track when longer than animation.
    ExtendToAudio,
    /// Force silent output (skip all audio tracks).
    Silent,
}

/// Independent audio track on the shared timeline (dialogue, SFX, ambience, or music).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioTrack {
    pub id: u32,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub character_id: Option<u32>,
    /// Start offset on the timeline in seconds (`>= 0.0`).
    #[serde(default)]
    pub offset_sec: f32,
    /// Linear gain multiplier (`0.0..=2.0`, default `1.0`).
    #[serde(default = "default_one_f32")]
    pub volume: f32,
    #[serde(default)]
    pub muted: bool,
}

impl AudioTrack {
    #[allow(dead_code)]
    pub fn new(id: u32, name: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            path: path.into(),
            character_id: None,
            offset_sec: 0.0,
            volume: 1.0,
            muted: false,
        }
    }
}

/// Resolved audio input ready for FFmpeg filter-complex mixing.
#[derive(Debug, Clone)]
pub struct ResolvedAudioTrack {
    pub path: PathBuf,
    pub offset_sec: f32,
    pub volume: f32,
}

/// Collects all unmuted audio tracks from `scene_tracks` and legacy `character_clips`.
/// Deduplicates identical `(path, offset_sec)` pairs cleanly.
pub fn collect_audio_tracks(
    scene_tracks: &[AudioTrack],
    clips: &BTreeMap<u32, AnimationClip>,
    project_dir: Option<&Path>,
) -> Vec<ResolvedAudioTrack> {
    let mut out = Vec::new();

    for tr in scene_tracks {
        if tr.muted || tr.path.trim().is_empty() {
            continue;
        }
        let vol = if tr.volume.is_finite() {
            tr.volume.clamp(0.0, 2.0)
        } else {
            1.0
        };
        if vol <= 1e-4 {
            continue;
        }
        out.push(ResolvedAudioTrack {
            path: resolve_asset_path(&tr.path, project_dir),
            offset_sec: if tr.offset_sec.is_finite() {
                tr.offset_sec.max(0.0)
            } else {
                0.0
            },
            volume: vol,
        });
    }

    for clip in clips.values() {
        if let Some(ref ap) = clip.audio_path {
            if !ap.trim().is_empty() {
                let p = resolve_asset_path(ap, project_dir);
                let already = out
                    .iter()
                    .any(|e| e.path == p && (e.offset_sec - 0.0).abs() < 1e-3);
                if !already {
                    out.push(ResolvedAudioTrack {
                        path: p,
                        offset_sec: 0.0,
                        volume: 1.0,
                    });
                }
            }
        }
    }

    out
}

/// Builds an FFmpeg `-filter_complex` string that mixes N audio tracks with:
/// - per-track start delay (`adelay`),
/// - per-track volume (`volume`),
/// - overlap preservation (`amix=normalize=0`),
/// - clipping prevention (`alimiter=limit=0.95`),
/// - exact duration matching via silence padding (`apad=whole_dur=...`) + trimming (`atrim=0:...`).
///
/// `first_input_idx` is the FFmpeg input index of `tracks[0]` (normally `1`, since `0` is rawvideo).
pub fn build_audio_filter_complex(
    tracks: &[ResolvedAudioTrack],
    first_input_idx: usize,
    target_duration_sec: f32,
) -> Option<String> {
    if tracks.is_empty() {
        return None;
    }
    let dur = target_duration_sec.max(0.01);
    let mut parts = Vec::with_capacity(tracks.len() + 1);
    let mut labels = Vec::with_capacity(tracks.len());

    for (i, tr) in tracks.iter().enumerate() {
        let idx = first_input_idx + i;
        let delay_ms = (tr.offset_sec.max(0.0) * 1000.0).round() as u64;
        let vol = tr.volume.clamp(0.0, 2.0);
        let label = format!("a{i}");
        let mut chain = format!(
            "[{idx}:a]aresample=44100,aformat=sample_fmts=fltp:channel_layouts=stereo,volume={vol:.4}"
        );
        if delay_ms > 0 {
            chain.push_str(&format!(",adelay={delay_ms}|{delay_ms}"));
        }
        // Trim individual tracks past target_duration so huge WAVs don't waste memory in amix
        chain.push_str(&format!(",atrim=0:{dur:.6},asetpts=PTS-STARTPTS[{label}]"));
        parts.push(chain);
        labels.push(format!("[{label}]"));
    }

    if tracks.len() == 1 {
        parts.push(format!(
            "[a0]apad=whole_dur={dur:.6},atrim=0:{dur:.6},alimiter=limit=0.95,asetpts=PTS-STARTPTS[aout]"
        ));
    } else {
        let joined = labels.join("");
        parts.push(format!(
            "{joined}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,apad=whole_dur={dur:.6},atrim=0:{dur:.6},alimiter=limit=0.95,asetpts=PTS-STARTPTS[aout]",
            tracks.len()
        ));
    }

    Some(parts.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_and_multi_track_filter_graphs_never_use_shortest_and_pad_to_exact_duration() {
        let single = vec![ResolvedAudioTrack {
            path: PathBuf::from("short.wav"),
            offset_sec: 0.0,
            volume: 1.0,
        }];
        let fg1 = build_audio_filter_complex(&single, 1, 3.0).unwrap();
        assert!(fg1.contains("apad=whole_dur=3.000000"));
        assert!(fg1.contains("atrim=0:3.000000"));
        assert!(fg1.contains("alimiter=limit=0.95"));
        assert!(fg1.ends_with("[aout]"));

        let multi = vec![
            ResolvedAudioTrack {
                path: PathBuf::from("speaker1.wav"),
                offset_sec: 0.25,
                volume: 0.9,
            },
            ResolvedAudioTrack {
                path: PathBuf::from("speaker2.wav"),
                offset_sec: 1.5,
                volume: 1.2,
            },
        ];
        let fg2 = build_audio_filter_complex(&multi, 1, 5.0).unwrap();
        assert!(fg2.contains("adelay=250|250"));
        assert!(fg2.contains("adelay=1500|1500"));
        assert!(fg2.contains("volume=0.9000"));
        assert!(fg2.contains("volume=1.2000"));
        assert!(fg2.contains("amix=inputs=2:duration=longest:dropout_transition=0:normalize=0"));
        assert!(fg2.contains("apad=whole_dur=5.000000"));
        assert!(fg2.contains("atrim=0:5.000000"));
    }

    #[test]
    fn collect_audio_tracks_skips_muted_and_deduplicates_legacy_clip_audio() {
        let mut t1 = AudioTrack::new(1, "Voice 1", "v1.wav");
        t1.muted = false;
        let mut t2 = AudioTrack::new(2, "Muted", "m.wav");
        t2.muted = true;

        let mut clips = BTreeMap::new();
        let mut c1 = AnimationClip::new("C1", 3.0);
        c1.audio_path = Some("v1.wav".into());
        clips.insert(1, c1);
        let mut c2 = AnimationClip::new("C2", 3.0);
        c2.audio_path = Some("v2.wav".into());
        clips.insert(2, c2);

        let resolved = collect_audio_tracks(&[t1, t2], &clips, None);
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].path, PathBuf::from("v1.wav"));
        assert_eq!(resolved[1].path, PathBuf::from("v2.wav"));
    }
}
