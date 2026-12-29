mod anim;
mod assets;
mod audio;
mod demos;
mod draw_list;
mod export;
mod export_verify;
mod fixtures;
mod history;
mod ink;
mod lipsync;
mod mesh2d;
mod model;
mod portable;
mod project;
mod recovery;
mod renderer;
mod rig;
mod sequence;
mod skeleton206;
mod sprites;
mod story;
mod ui;
mod unicode_text;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anim::AnimationClip;
use audio::AudioDurationPolicy;
use demos::demo_jungle_dhaba_story;
use eframe::egui;
use export::{export_mp4_verified, ExportConfig, ExportOptions};
use lipsync::generate_text_lipsync;
use model::{demo_scene, preset_meera, FramingMode, Vec2f};
use project::{load_project, save_project, ProjectFile};
use story::{export_story_mp4_verified, StoryFile};
use ui::CartoonApp;

/// Resolves per-character clips WITHOUT silently injecting demo animation into static projects!
fn resolve_render_clips(project: &ProjectFile) -> (BTreeMap<u32, AnimationClip>, f32) {
    let clips = project.resolve_clips();
    if project.scene.characters.is_empty() {
        return (BTreeMap::new(), project.max_duration());
    }
    let mut max_dur = project.max_duration();
    for c in clips.values() {
        max_dur = max_dur.max(c.duration);
    }
    (clips, max_dur.max(0.5))
}

fn parse_framing(val: Option<String>) -> Option<FramingMode> {
    match val.as_deref()?.trim().to_ascii_lowercase().as_str() {
        "fit" => Some(FramingMode::Fit),
        "fill" => Some(FramingMode::Fill),
        "manual" => Some(FramingMode::Manual),
        "focus" | "characterfocus" | "character_focus" => Some(FramingMode::CharacterFocus),
        _ => None,
    }
}

fn parse_audio_policy(val: Option<String>) -> Option<AudioDurationPolicy> {
    match val.as_deref()?.trim().to_ascii_lowercase().as_str() {
        "pad" | "padtotimeline" | "timeline" => Some(AudioDurationPolicy::PadToTimeline),
        "extend" | "extendtoaudio" | "audio" => Some(AudioDurationPolicy::ExtendToAudio),
        "silent" | "mute" | "none" => Some(AudioDurationPolicy::Silent),
        _ => None,
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let allow_missing = args.iter().any(|a| a == "--allow-missing-assets");
    let framing_override = parse_framing(arg_value(&args, "--framing"));
    let audio_policy_override = parse_audio_policy(arg_value(&args, "--audio-policy"));
    let unicode_font_override = arg_value(&args, "--unicode-font").map(PathBuf::from);
    let verify_json_out = arg_value(&args, "--verify-json").map(PathBuf::from);

    if let Some(src) = arg_value(&args, "--package") {
        let result = arg_value(&args, "--out")
            .ok_or_else(|| "Supply --out NEW_FOLDER".to_string())
            .and_then(|out| {
                portable::package(std::path::Path::new(&src), std::path::Path::new(&out))
            });
        match result {
            Ok(path) => println!("Packaged {}", path.display()),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }

    if let Some(fixture_name) = arg_value(&args, "--generate-fixture") {
        let out_dir = arg_value(&args, "--out")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("robu_fixture"));
        match fixture_name.trim().to_ascii_lowercase().as_str() {
            name @ ("robu" | "actions") => match if name == "actions" {
                fixtures::generate_actions(&out_dir)
            } else {
                fixtures::generate_robu_fixture(&out_dir)
            } {
                Ok(p) => {
                    println!("Generated reproducible {name} fixture -> {}", p.display());
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("Fixture generation failed: {e}");
                    std::process::exit(1);
                }
            },
            other => {
                eprintln!("Unknown fixture '{other}'. Supported: robu, actions");
                std::process::exit(1);
            }
        }
    }

    if args.iter().any(|a| a == "--demo-story") {
        let out_path = arg_value(&args, "--out")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("jungle_dhaba_demo.mp4"));
        let width = arg_value(&args, "--width")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1280);
        let height = arg_value(&args, "--height")
            .and_then(|s| s.parse().ok())
            .unwrap_or(720);
        let fps = arg_value(&args, "--fps")
            .and_then(|s| s.parse().ok())
            .unwrap_or(24);

        let story = demo_jungle_dhaba_story();
        let opts = ExportOptions {
            allow_missing_assets: allow_missing,
            framing_override,
            audio_policy_override,
            unicode_font_override,
            ..Default::default()
        };
        println!(
            "Rendering multi-shot story '{}' ({} shots, {:.2}s) -> {} ({}x{} @ {}fps)...",
            story.title,
            story.shots.len(),
            story.total_duration(),
            out_path.display(),
            width,
            height,
            fps
        );
        match export_story_mp4_verified(
            &story,
            &out_path,
            &ExportConfig { width, height, fps },
            &opts,
        ) {
            Ok(res) => {
                if let Some(vp) = verify_json_out {
                    let _ = fs::write(
                        &vp,
                        serde_json::to_string_pretty(&res.verification).unwrap_or_default(),
                    );
                }
                println!(
                    "Done! Verified {} frames ({:.3}s, {}x{} {}) -> {} in {}ms",
                    res.verification.actual_frames,
                    res.verification.actual_duration_sec,
                    res.verification.actual_width,
                    res.verification.actual_height,
                    res.verification.actual_codec,
                    out_path.display(),
                    res.elapsed_ms
                );
                return Ok(());
            }
            Err(e) => {
                eprintln!("Story export failed: {e}");
                std::process::exit(1);
            }
        }
    }

    if let Some(story_path) = arg_value(&args, "--story") {
        let out_path = arg_value(&args, "--out")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("story_output.mp4"));
        let width = arg_value(&args, "--width")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1280);
        let height = arg_value(&args, "--height")
            .and_then(|s| s.parse().ok())
            .unwrap_or(720);
        let fps = arg_value(&args, "--fps")
            .and_then(|s| s.parse().ok())
            .unwrap_or(24);

        let text = match fs::read_to_string(&story_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("Failed to read story {story_path}: {e}");
                std::process::exit(1);
            }
        };
        let clean = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
        let story: StoryFile = match serde_json::from_str(clean) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Failed to parse story JSON: {e}");
                std::process::exit(1);
            }
        };
        let proj_dir = Path::new(&story_path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf);
        let opts = ExportOptions {
            project_dir: proj_dir,
            allow_missing_assets: allow_missing,
            framing_override,
            audio_policy_override,
            unicode_font_override,
            ..Default::default()
        };
        match export_story_mp4_verified(
            &story,
            &out_path,
            &ExportConfig { width, height, fps },
            &opts,
        ) {
            Ok(res) => {
                if let Some(vp) = verify_json_out {
                    let _ = fs::write(
                        &vp,
                        serde_json::to_string_pretty(&res.verification).unwrap_or_default(),
                    );
                }
                println!(
                    "Done! Verified {} frames ({:.3}s, audio={}) -> {} in {}ms",
                    res.verification.actual_frames,
                    res.verification.actual_duration_sec,
                    res.verification.has_audio,
                    out_path.display(),
                    res.elapsed_ms
                );
                return Ok(());
            }
            Err(e) => {
                eprintln!("Story export failed: {e}");
                std::process::exit(1);
            }
        }
    }

    if args.iter().any(|a| a == "--demo-video") {
        let out_path = arg_value(&args, "--out")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("demo_cartoon.mp4"));
        let width = arg_value(&args, "--width")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1280);
        let height = arg_value(&args, "--height")
            .and_then(|s| s.parse().ok())
            .unwrap_or(720);
        let fps = arg_value(&args, "--fps")
            .and_then(|s| s.parse().ok())
            .unwrap_or(24);

        let mut scene = demo_scene();
        scene.characters[0].root_position = Vec2f::new(-155.0, 45.0);
        scene.characters[0].rest_root_position = Vec2f::new(-155.0, 45.0);
        scene.characters[0].speech_text = "Namaste! Main Chintu hoon!".into();
        scene.characters[0].show_bubble = true;

        let mut meera = preset_meera(2, Vec2f::new(155.0, 45.0));
        meera.flip_x = true;
        meera.scale = 0.96;
        if let Some(b) = meera.bone_mut(6) {
            b.set_rotation_clamped(1.6);
        }
        if let Some(b) = meera.bone_mut(7) {
            b.set_rotation_clamped(-1.1);
        }
        scene.characters.push(meera);

        let mut clip = anim::demo_wave_clip(&scene.characters[0]);
        clip.mouth_events =
            generate_text_lipsync("Namaste dosto! Aaj hum cartoon banate hain!", 0.2, 2.5);

        let proj = ProjectFile::new(scene.clone(), clip.clone());
        let mut clips = BTreeMap::new();
        clips.insert(1, clip.clone());

        let opts = ExportOptions {
            allow_missing_assets: allow_missing,
            framing_override,
            audio_policy_override,
            unicode_font_override,
            ..Default::default()
        };
        if let Some(save_path) = arg_value(&args, "--save-project") {
            let _ = save_project(Path::new(&save_path), &proj);
        }

        println!(
            "Rendering demo cartoon MP4 -> {} ({}x{} @ {}fps)...",
            out_path.display(),
            width,
            height,
            fps
        );
        match export_mp4_verified(
            &scene,
            &clips,
            clip.duration,
            None,
            &out_path,
            &ExportConfig { width, height, fps },
            &opts,
        ) {
            Ok(res) => {
                if let Some(vp) = verify_json_out {
                    let _ = fs::write(
                        &vp,
                        serde_json::to_string_pretty(&res.verification).unwrap_or_default(),
                    );
                }
                println!(
                    "Done! Verified {} frames ({:.3}s) -> {} in {}ms",
                    res.verification.actual_frames,
                    res.verification.actual_duration_sec,
                    out_path.display(),
                    res.elapsed_ms
                );
                return Ok(());
            }
            Err(e) => {
                eprintln!("Export failed: {e}");
                std::process::exit(1);
            }
        }
    }

    if let Some(project_file) = arg_value(&args, "--render") {
        let out_path = arg_value(&args, "--out")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("output.mp4"));
        let width = arg_value(&args, "--width")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1280);
        let height = arg_value(&args, "--height")
            .and_then(|s| s.parse().ok())
            .unwrap_or(720);
        let fps = arg_value(&args, "--fps")
            .and_then(|s| s.parse().ok())
            .unwrap_or(24);

        let project_path = PathBuf::from(&project_file);
        let project = match load_project(&project_path) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Failed to load project: {e}");
                std::process::exit(1);
            }
        };

        let (clips, duration) = resolve_render_clips(&project);
        let proj_dir = project_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf);
        let opts = ExportOptions {
            project_dir: proj_dir,
            allow_missing_assets: allow_missing,
            framing_override,
            audio_policy_override,
            unicode_font_override,
            ..Default::default()
        };

        println!(
            "Rendering {} -> {} ({}x{} @ {}fps)...",
            project_file,
            out_path.display(),
            width,
            height,
            fps
        );
        match export_mp4_verified(
            &project.scene,
            &clips,
            duration,
            None,
            &out_path,
            &ExportConfig { width, height, fps },
            &opts,
        ) {
            Ok(res) => {
                if let Some(vp) = verify_json_out {
                    let _ = fs::write(
                        &vp,
                        serde_json::to_string_pretty(&res.verification).unwrap_or_default(),
                    );
                }
                println!(
                    "Done! Verified {} frames ({:.3}s, audio={}) -> {} in {}ms",
                    res.verification.actual_frames,
                    res.verification.actual_duration_sec,
                    res.verification.has_audio,
                    out_path.display(),
                    res.elapsed_ms
                );
                return Ok(());
            }
            Err(e) => {
                eprintln!("Export failed: {e}");
                std::process::exit(1);
            }
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Cartoon Studio (Rust 2D)")
            .with_inner_size([1320.0, 820.0])
            .with_min_inner_size([920.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Cartoon Studio",
        options,
        Box::new(|cc| {
            let _ = unicode_text::install_egui_unicode_fallback(&cc.egui_ctx);
            Ok(Box::<CartoonApp>::default())
        }),
    )
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::blank_scene;

    #[test]
    fn resolve_render_clips_handles_empty_characters_without_panicking() {
        let mut scene = blank_scene();
        scene.characters.clear();
        let project = ProjectFile::new(scene, AnimationClip::new("Blank", 2.5));

        let (clips, dur) = resolve_render_clips(&project);
        assert!(clips.is_empty());
        assert!((dur - 2.5).abs() < 1e-4);
    }

    #[test]
    fn resolve_render_clips_does_not_inject_demo_animation_into_static_project() {
        let scene = demo_scene();
        let project = ProjectFile::new(scene, AnimationClip::new("Static", 2.0));

        let (clips, dur) = resolve_render_clips(&project);
        assert!((dur - 2.0).abs() < 1e-4);
        assert!(
            clips[&1].keyframes.is_empty(),
            "Static project must stay static"
        );
        assert!(
            clips[&1].mouth_events.is_empty(),
            "Static project must not inject demo lip-sync"
        );
    }

    #[test]
    fn resolve_render_clips_preserves_existing_content_on_empty_scene() {
        let mut scene = blank_scene();
        scene.characters.clear();
        let mut orig = AnimationClip::new("Custom", 3.0);
        orig.mouth_events.push(anim::MouthEvent {
            time: 0.5,
            shape: model::MouthShape::Open,
        });
        let project = ProjectFile::new(scene, orig);

        let (_clips, dur) = resolve_render_clips(&project);
        assert!((dur - 3.0).abs() < 1e-4);
    }
}
