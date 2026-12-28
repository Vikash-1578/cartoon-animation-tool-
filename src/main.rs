mod anim;
mod app;
mod draw_list;
mod export;
mod lipsync;
mod model;
mod project;
mod renderer;
mod rig;
mod sprites;
mod story;

use std::fs;
use std::path::PathBuf;

use anim::{demo_talk_clip, demo_wave_clip};
use app::CartoonApp;
use eframe::egui;
use export::{export_mp4, ExportConfig};
use lipsync::generate_text_lipsync;
use model::{demo_scene, preset_meera, Vec2f};
use project::{load_project, save_project, ProjectFile};
use story::{demo_jungle_dhaba_story, export_story_mp4, StoryFile};

fn resolve_render_clip(project: &ProjectFile) -> anim::AnimationClip {
    if !project.clip.keyframes.is_empty() || !project.clip.mouth_events.is_empty() {
        return project.clip.clone();
    }
    if let Some(first) = project.scene.characters.first() {
        demo_talk_clip(first)
    } else {
        anim::AnimationClip::new("Empty Scene", project.clip.duration.max(1.0))
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--demo-story") {
        let out_path = arg_value(&args, "--out")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("jungle_dhaba_demo.mp4"));
        let width = arg_value(&args, "--width").and_then(|s| s.parse().ok()).unwrap_or(1280);
        let height = arg_value(&args, "--height").and_then(|s| s.parse().ok()).unwrap_or(720);
        let fps = arg_value(&args, "--fps").and_then(|s| s.parse().ok()).unwrap_or(30);

        let story = demo_jungle_dhaba_story();
        println!(
            "Rendering multi-shot story '{}' ({} shots, {:.1}s) -> {} ({}x{} @ {}fps)...",
            story.title,
            story.shots.len(),
            story.total_duration(),
            out_path.display(),
            width,
            height,
            fps
        );
        match export_story_mp4(&story, &out_path, &ExportConfig { width, height, fps }) {
            Ok(frames) => {
                println!("Done! Rendered {} frames to {}", frames, out_path.display());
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
        let width = arg_value(&args, "--width").and_then(|s| s.parse().ok()).unwrap_or(1280);
        let height = arg_value(&args, "--height").and_then(|s| s.parse().ok()).unwrap_or(720);
        let fps = arg_value(&args, "--fps").and_then(|s| s.parse().ok()).unwrap_or(30);

        let text = match fs::read_to_string(&story_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("Failed to read story {story_path}: {e}");
                std::process::exit(1);
            }
        };
        let story: StoryFile = match serde_json::from_str(&text) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Failed to parse story JSON: {e}");
                std::process::exit(1);
            }
        };
        match export_story_mp4(&story, &out_path, &ExportConfig { width, height, fps }) {
            Ok(frames) => {
                println!("Done! Rendered {} frames to {}", frames, out_path.display());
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
        let width = arg_value(&args, "--width").and_then(|s| s.parse().ok()).unwrap_or(1280);
        let height = arg_value(&args, "--height").and_then(|s| s.parse().ok()).unwrap_or(720);
        let fps = arg_value(&args, "--fps").and_then(|s| s.parse().ok()).unwrap_or(30);

        let mut scene = demo_scene();
        scene.characters[0].root_position = Vec2f::new(-155.0, 45.0);
        scene.characters[0].rest_root_position = Vec2f::new(-155.0, 45.0);
        scene.characters[0].speech_text = "Namaste! Main Chintu hoon!".into();
        scene.characters[0].show_bubble = true;

        let mut meera = preset_meera(2, Vec2f::new(155.0, 45.0));
        meera.flip_x = true;
        meera.scale = 0.96;
        meera.bone_mut(6).unwrap().set_rotation_clamped(1.6);
        meera.bone_mut(7).unwrap().set_rotation_clamped(-1.1);
        scene.characters.push(meera);

        let mut clip = demo_wave_clip(&scene.characters[0]);
        clip.mouth_events = generate_text_lipsync("Namaste dosto! Aaj hum cartoon banate hain!", 0.2, 2.5);

        let proj = ProjectFile::new(scene.clone(), clip.clone());
        let _ = save_project(&PathBuf::from("demo_scene.cartoon.json"), &proj);

        println!("Rendering demo cartoon MP4 -> {} ({}x{} @ {}fps)...", out_path.display(), width, height, fps);
        match export_mp4(&scene, &clip, &out_path, &ExportConfig { width, height, fps }) {
            Ok(frames) => {
                println!("Done! Rendered {} frames to {}", frames, out_path.display());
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
        let width = arg_value(&args, "--width").and_then(|s| s.parse().ok()).unwrap_or(1280);
        let height = arg_value(&args, "--height").and_then(|s| s.parse().ok()).unwrap_or(720);
        let fps = arg_value(&args, "--fps").and_then(|s| s.parse().ok()).unwrap_or(30);

        let project = match load_project(&PathBuf::from(&project_file)) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Failed to load project: {e}");
                std::process::exit(1);
            }
        };

        let clip = resolve_render_clip(&project);

        println!("Rendering {} -> {} ({}x{} @ {}fps)...", project_file, out_path.display(), width, height, fps);
        match export_mp4(&project.scene, &clip, &out_path, &ExportConfig { width, height, fps }) {
            Ok(frames) => {
                println!("Done! Rendered {} frames to {}", frames, out_path.display());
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
            .with_title("Cartoon Maker Pro (Rust 2D Studio)")
            .with_inner_size([1320.0, 820.0])
            .with_min_inner_size([920.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Cartoon Maker Pro",
        options,
        Box::new(|_cc| Ok(Box::<CartoonApp>::default())),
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
    fn resolve_render_clip_handles_empty_characters_without_panicking() {
        let mut scene = blank_scene();
        scene.characters.clear();
        let project = ProjectFile::new(scene, anim::AnimationClip::new("Blank", 2.5));

        let clip = resolve_render_clip(&project);
        assert!(clip.keyframes.is_empty());
        assert!((clip.duration - 2.5).abs() < 1e-4);
    }

    #[test]
    fn resolve_render_clip_preserves_existing_keyframes_and_empty_scene() {
        let mut scene = blank_scene();
        scene.characters.clear();
        let mut orig = anim::AnimationClip::new("Custom", 3.0);
        orig.mouth_events.push(anim::MouthEvent {
            time: 0.5,
            shape: model::MouthShape::Open,
        });
        let project = ProjectFile::new(scene, orig);

        let clip = resolve_render_clip(&project);
        assert_eq!(clip.name, "Custom");
        assert_eq!(clip.mouth_events.len(), 1);
    }
}
