use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::anim::AnimationClip;
use crate::assets::resolve_asset_path;
use crate::story::StoryFile;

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
    /// Extend output video duration to the latest active (unmuted) audio endpoint
    /// while holding the final valid animation frame.
    ExtendToAudio,
    /// Force silent output (skip all audio tracks).
    Silent,
}

/// Independent audio track on the shared timeline (dialogue, SFX, ambience, or music).
///
/// Timing semantics:
/// - In `StoryFile.audio_tracks`: `offset_sec` is relative to global story start (`t = 0.0`).
/// - In `StoryShot.audio_tracks` and `StoryShot.scene.audio_tracks`: `offset_sec` is relative
///   to that shot's exact cumulative start frame (`shot_start_sec`).
/// - In standalone `Scene.audio_tracks` and `AnimationClip.audio_path`: `offset_sec` is relative
///   to project start (`t = 0.0`).
/// - Negative `offset_sec` trims the head of the audio clip (`atrim=start=|offset_sec|`) so it
///   enters mid-clip at timeline `t = 0.0`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioTrack {
    pub id: u32,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub character_id: Option<u32>,
    /// Start offset in seconds. Positive delays start; negative trims leading audio.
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
    #[allow(dead_code)]
    pub label: String,
    pub path: PathBuf,
    pub offset_sec: f32,
    pub volume: f32,
}

/// Collects all unmuted audio tracks from `scene_tracks` and legacy `character_clips`.
///
/// Intentional repeated clips at different offsets (or distinct `AudioTrack` entries) are ALL kept.
/// Deduplication only suppresses an accidental duplicate when a legacy `clip.audio_path` references
/// the exact same file at `offset_sec == 0.0` as an already-added explicit `scene_track`.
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
            label: tr.name.clone(),
            path: resolve_asset_path(&tr.path, project_dir),
            offset_sec: if tr.offset_sec.is_finite() {
                tr.offset_sec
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
                let already_explicit = scene_tracks.iter().any(|t| {
                    !t.muted
                        && resolve_asset_path(&t.path, project_dir) == p
                        && t.offset_sec.abs() < 1e-3
                });
                if !already_explicit {
                    out.push(ResolvedAudioTrack {
                        label: format!("Clip '{}'", clip.name),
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

/// Unified story audio resolver collecting ALL active tracks across:
/// 1. `story.audio_tracks` (global story timeline)
/// 2. `shot.scene.audio_tracks` (nested scene-level audio shifted by `shot_start_sec`)
/// 3. `shot.audio_tracks` (shot-level audio shifted by `shot_start_sec`)
/// 4. `shot.character_clips` legacy `audio_path` (shifted by `shot_start_sec`)
///
/// Intentional repeats across different shots or offsets are always preserved.
pub fn collect_story_audio_tracks(
    story: &StoryFile,
    shot_ranges: &[(usize, usize)],
    fps: u32,
    project_dir: Option<&Path>,
) -> Vec<ResolvedAudioTrack> {
    let mut all = collect_audio_tracks(&story.audio_tracks, &BTreeMap::new(), project_dir);
    let fps_f = fps.max(1) as f32;

    for (shot, &(start_f, _)) in story.shots.iter().zip(shot_ranges.iter()) {
        let shot_offset = start_f as f32 / fps_f;

        // Combine nested scene-level tracks AND shot-level tracks cleanly!
        let mut combined_tracks =
            Vec::with_capacity(shot.scene.audio_tracks.len() + shot.audio_tracks.len());
        combined_tracks.extend(shot.scene.audio_tracks.iter().cloned());
        combined_tracks.extend(shot.audio_tracks.iter().cloned());

        let shot_resolved =
            collect_audio_tracks(&combined_tracks, &shot.character_clips, project_dir);
        for mut tr in shot_resolved {
            tr.offset_sec += shot_offset;
            all.push(tr);
        }
    }

    all
}

/// Builds an FFmpeg `-filter_complex` string that mixes N audio tracks with:
/// - negative offset head-trim (`atrim=start=...`),
/// - positive offset delay (`adelay`),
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
        let vol = tr.volume.clamp(0.0, 2.0);
        let label = format!("a{i}");
        let mut chain = format!(
            "[{idx}:a]aresample=44100,aformat=sample_fmts=fltp:channel_layouts=stereo,volume={vol:.4}"
        );

        if tr.offset_sec < -1e-4 {
            // Negative offset trims the leading portion of the clip so it starts mid-stream at t=0.
            let trim_start = (-tr.offset_sec).max(0.0);
            chain.push_str(&format!(
                ",atrim=start={trim_start:.6}:end={:.6},asetpts=PTS-STARTPTS",
                trim_start + dur
            ));
        } else {
            let delay_ms = (tr.offset_sec.max(0.0) * 1000.0).round() as u64;
            if delay_ms > 0 {
                chain.push_str(&format!(",adelay={delay_ms}|{delay_ms}"));
            }
            chain.push_str(&format!(",atrim=0:{dur:.6},asetpts=PTS-STARTPTS"));
        }
        chain.push_str(&format!("[{label}]"));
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
    use crate::model::{blank_scene, Camera2D};
    use crate::story::StoryShot;

    #[test]
    fn single_and_multi_track_filter_graphs_never_use_shortest_and_pad_to_exact_duration() {
        let single = vec![ResolvedAudioTrack {
            label: "Short".into(),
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
                label: "S1".into(),
                path: PathBuf::from("speaker1.wav"),
                offset_sec: 0.25,
                volume: 0.9,
            },
            ResolvedAudioTrack {
                label: "S2".into(),
                path: PathBuf::from("speaker2.wav"),
                offset_sec: -0.5,
                volume: 1.2,
            },
        ];
        let fg2 = build_audio_filter_complex(&multi, 1, 5.0).unwrap();
        assert!(fg2.contains("adelay=250|250"));
        assert!(fg2.contains("atrim=start=0.500000:end=5.500000"));
        assert!(fg2.contains("amix=inputs=2:duration=longest:dropout_transition=0:normalize=0"));
        assert!(fg2.contains("apad=whole_dur=5.000000"));
    }

    #[test]
    fn collect_audio_tracks_skips_muted_and_deduplicates_only_legacy_zero_offset() {
        let mut t1 = AudioTrack::new(1, "Voice 1", "v1.wav");
        t1.muted = false;
        let mut t2 = AudioTrack::new(2, "Muted", "m.wav");
        t2.muted = true;
        let mut t3 = AudioTrack::new(3, "Repeat Later", "v1.wav");
        t3.offset_sec = 2.0;

        let mut clips = BTreeMap::new();
        let mut c1 = AnimationClip::new("C1", 3.0);
        c1.audio_path = Some("v1.wav".into());
        clips.insert(1, c1);
        let mut c2 = AnimationClip::new("C2", 3.0);
        c2.audio_path = Some("v2.wav".into());
        clips.insert(2, c2);

        let resolved = collect_audio_tracks(&[t1, t2, t3], &clips, None);
        assert_eq!(resolved.len(), 3); // v1@0, v1@2.0 (intentional repeat!), v2@0
        assert_eq!(resolved[0].offset_sec, 0.0);
        assert_eq!(resolved[1].offset_sec, 2.0);
        assert_eq!(resolved[2].path, PathBuf::from("v2.wav"));
    }

    #[test]
    fn collect_story_audio_includes_nested_scene_shot_global_and_clip_tracks() {
        let mut scene1 = blank_scene();
        scene1
            .audio_tracks
            .push(AudioTrack::new(1, "SceneSFX", "scene.wav"));
        let mut shot1_tr = AudioTrack::new(2, "ShotVO", "shot.wav");
        shot1_tr.offset_sec = 0.25;
        let mut scene2 = blank_scene();
        scene2
            .audio_tracks
            .push(AudioTrack::new(3, "Scene2SFX", "scene.wav")); // intentional repeat in shot 2

        let story = StoryFile {
            version: 1,
            title: "NestedAudioTest".into(),
            subtitle_font_path: None,
            audio_tracks: vec![AudioTrack::new(99, "GlobalBGM", "bgm.wav")],
            audio_duration_policy: AudioDurationPolicy::PadToTimeline,
            shots: vec![
                StoryShot {
                    name: "S1".into(),
                    duration: 2.0,
                    scene: scene1,
                    character_clips: BTreeMap::new(),
                    camera_start: Camera2D::default(),
                    camera_end: Camera2D::default(),
                    fade_in: 0.0,
                    fade_out: 0.0,
                    subtitle: None,
                    audio_tracks: vec![shot1_tr],
                },
                StoryShot {
                    name: "S2".into(),
                    duration: 2.0,
                    scene: scene2,
                    character_clips: BTreeMap::new(),
                    camera_start: Camera2D::default(),
                    camera_end: Camera2D::default(),
                    fade_in: 0.0,
                    fade_out: 0.0,
                    subtitle: None,
                    audio_tracks: Vec::new(),
                },
            ],
        };

        let ranges = vec![(0, 48), (48, 48)];
        let tracks = collect_story_audio_tracks(&story, &ranges, 24, None);
        assert_eq!(tracks.len(), 4);
        assert_eq!(tracks[0].path, PathBuf::from("bgm.wav"));
        assert!((tracks[0].offset_sec - 0.0).abs() < 1e-4);
        assert_eq!(tracks[1].path, PathBuf::from("scene.wav"));
        assert!((tracks[1].offset_sec - 0.0).abs() < 1e-4);
        assert_eq!(tracks[2].path, PathBuf::from("shot.wav"));
        assert!((tracks[2].offset_sec - 0.25).abs() < 1e-4);
        assert_eq!(tracks[3].path, PathBuf::from("scene.wav"));
        assert!((tracks[3].offset_sec - 2.0).abs() < 1e-4);
    }
}
