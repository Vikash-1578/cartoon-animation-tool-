mod panels;
mod timeline;
mod top_bar;
mod viewport;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use eframe::egui::{self, Vec2};

use crate::anim::{AnimationClip, Easing, Keyframe};
use crate::export::{apply_character_clips, ExportConfig};
use crate::history::{EditAction, History};
use crate::model::{demo_scene, Character, PropKind, Scene, Vec2f};
use crate::renderer::TextureCache;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolMode {
    Pose,
    Draw,
    Erase,
    MoveSprite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeftTab {
    Layers,
    Rig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RightTab {
    Bone,
    Sprite,
    Character,
    LipSync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExportPreset {
    Hd720p,
    FullHd1080p,
    VerticalShorts,
}

impl ExportPreset {
    pub(super) fn dims(self) -> (u32, u32) {
        match self {
            ExportPreset::Hd720p => (1280, 720),
            ExportPreset::FullHd1080p => (1920, 1080),
            ExportPreset::VerticalShorts => (720, 1280),
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            ExportPreset::Hd720p => "720p (16:9)",
            ExportPreset::FullHd1080p => "1080p (16:9)",
            ExportPreset::VerticalShorts => "Shorts (9:16)",
        }
    }
}

/// Pending drag snapshot for batched single-step Undo/Redo.
pub(super) enum PendingDrag {
    Bone {
        char_id: u32,
        bone_id: u32,
        before_rot: f32,
        before_pos: Vec2f,
    },
    Ik {
        char_id: u32,
        upper_id: u32,
        upper_before: f32,
        lower_id: u32,
        lower_before: f32,
    },
    Sprite {
        sprite_id: u32,
        before_offset: Vec2f,
    },
}

pub struct CartoonApp {
    pub(super) scene: Scene,
    pub(super) active_char_id: u32,
    pub(super) tool_mode: ToolMode,
    pub(super) left_tab: LeftTab,
    pub(super) right_tab: RightTab,
    pub(super) show_bones: bool,
    pub(super) show_detail_bones: bool,
    pub(super) show_ik: bool,
    pub(super) bone_filter: String,
    pub(super) selected_bone: Option<u32>,
    pub(super) selected_sprite: Option<u32>,
    pub(super) active_ik_drag: Option<usize>,
    pub(super) active_bone_drag: Option<u32>,
    pub(super) active_stroke_id: Option<u32>,
    pub(super) pending_drag: Option<PendingDrag>,
    pub(super) hovered_ik: Option<usize>,
    pub(super) pan: Vec2,
    pub(super) zoom: f32,

    // Grease Pencil settings
    pub(super) brush_color: [u8; 4],
    pub(super) brush_size: f32,
    pub(super) draw_on_selected_bone: bool,

    // Import / Rig inputs
    pub(super) bg_path_input: String,
    pub(super) sprite_path_input: String,
    pub(super) attach_sprite_to_bone: bool,
    pub(super) new_bone_name: String,

    // 2D Mesh Deformation (Skinning) UI state
    pub(super) mesh_cols: u32,
    pub(super) mesh_rows: u32,
    pub(super) mesh_falloff: f32,
    pub(super) mesh_bind_bones: BTreeSet<u32>,
    pub(super) show_mesh_wireframe: bool,

    // Live GPU texture cache
    pub(super) tex_cache: TextureCache,

    // Multi-character timeline state
    pub(super) clips: BTreeMap<u32, AnimationClip>,
    pub(super) duration: f32,
    pub(super) fps: f32,
    pub(super) current_time: f32,
    pub(super) playing: bool,
    pub(super) looping: bool,
    pub(super) auto_key: bool,
    pub(super) selected_easing: Easing,
    pub(super) last_tick: Option<Instant>,

    // Undo / Redo history & revision-based project safety
    pub(super) history: History,
    pub(super) dirty: bool,
    pub(super) saved_revision: usize,
    pub(super) direct_dirty_edits: u64,
    pub(super) last_autosave: Instant,
    pub(super) show_close_confirm: bool,
    pub(super) recovery_candidate: Option<PathBuf>,
    pub(super) export_cancel: Arc<std::sync::atomic::AtomicBool>,
    pub(super) framing_override: Option<crate::model::FramingMode>,

    // Save / Load & MP4 Export
    pub(super) project_path: String,
    pub(super) export_path: String,
    pub(super) export_preset: ExportPreset,
    pub(super) export_status: Arc<Mutex<Option<(String, bool)>>>,
    pub(super) exporting: Arc<Mutex<bool>>,

    // Lip-Sync inputs
    pub(super) wav_path_input: String,
    pub(super) dialogue_input: String,

    pub(super) new_prop_kind: PropKind,
    pub(super) status_msg: Option<(String, bool)>,
}

impl Default for CartoonApp {
    fn default() -> Self {
        Self {
            scene: demo_scene(),
            active_char_id: 1,
            tool_mode: ToolMode::Pose,
            left_tab: LeftTab::Layers,
            right_tab: RightTab::Bone,
            show_bones: true,
            show_detail_bones: false,
            show_ik: true,
            bone_filter: String::new(),
            selected_bone: Some(7),
            selected_sprite: None,
            active_ik_drag: None,
            active_bone_drag: None,
            active_stroke_id: None,
            pending_drag: None,
            hovered_ik: None,
            pan: Vec2::ZERO,
            zoom: 1.0,
            brush_color: [42, 34, 48, 255],
            brush_size: 5.0,
            draw_on_selected_bone: false,
            bg_path_input: String::new(),
            sprite_path_input: String::new(),
            attach_sprite_to_bone: true,
            new_bone_name: "Custom Bone".into(),
            mesh_cols: 8,
            mesh_rows: 8,
            mesh_falloff: 45.0,
            mesh_bind_bones: BTreeSet::new(),
            show_mesh_wireframe: true,
            tex_cache: TextureCache::default(),
            clips: BTreeMap::new(),
            duration: 3.0,
            fps: 30.0,
            current_time: 0.0,
            playing: false,
            looping: true,
            auto_key: false,
            selected_easing: Easing::Smooth,
            last_tick: None,
            history: History::default(),
            dirty: false,
            saved_revision: 0,
            direct_dirty_edits: 0,
            last_autosave: Instant::now(),
            show_close_confirm: false,
            recovery_candidate: crate::project::has_recovery_file(std::path::Path::new(
                "my_cartoon.cartoon.json",
            )),
            export_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            framing_override: None,
            project_path: "my_cartoon.cartoon.json".into(),
            export_path: "cartoon_export.mp4".into(),
            export_preset: ExportPreset::Hd720p,
            export_status: Arc::new(Mutex::new(None)),
            exporting: Arc::new(Mutex::new(false)),
            wav_path_input: String::new(),
            dialogue_input: "Namaste dosto! Aaj hum cartoon banate hain!".into(),
            new_prop_kind: PropKind::Hut,
            status_msg: None,
        }
    }
}

impl eframe::App for CartoonApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_export_status(ctx);
        self.handle_shortcuts(ctx);
        self.handle_close_guard(ctx);
        self.maybe_autosave();
        self.advance_playback(ctx);

        self.top_bar(ctx);
        self.left_panel(ctx);
        self.right_panel(ctx);
        self.bottom_timeline(ctx);
        self.center_viewport(ctx);
        self.draw_safety_dialogs(ctx);
    }
}

impl CartoonApp {
    fn handle_close_guard(&mut self, ctx: &egui::Context) {
        if self.dirty && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.show_close_confirm = true;
        }
    }

    fn maybe_autosave(&mut self) {
        if self.dirty && self.last_autosave.elapsed().as_secs() >= 30 {
            let p = PathBuf::from(self.project_path.trim());
            let proj = crate::project::ProjectFile::new_multi(
                self.scene.clone(),
                self.clips.clone(),
                self.active_char_id,
                self.duration,
            );
            if let Err(e) = crate::project::save_autosave_atomic(&p, &proj) {
                self.status_msg = Some((format!("Autosave failed: {e}"), true));
            }
            self.last_autosave = Instant::now();
        }
    }

    pub(super) fn push_history(&mut self, action: EditAction) {
        self.history.push(action);
        self.sync_dirty_from_history();
    }

    pub(super) fn sync_dirty_from_history(&mut self) {
        self.dirty = self.direct_dirty_edits > 0 || self.history.undo_len() != self.saved_revision;
    }

    pub(super) fn mark_saved(&mut self) {
        self.saved_revision = self.history.undo_len();
        self.direct_dirty_edits = 0;
        self.dirty = false;
    }

    pub(super) fn mark_direct_dirty(&mut self) {
        self.direct_dirty_edits = self.direct_dirty_edits.saturating_add(1);
        self.dirty = true;
    }

    fn draw_safety_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(rec_path) = self.recovery_candidate.clone() {
            egui::Window::new("Recovery Available")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!(
                        "An autosave recovery file was found:\n{}",
                        rec_path.display()
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Recover").clicked() {
                            if let Ok(proj) = crate::project::load_project(&rec_path) {
                                self.duration = proj.max_duration();
                                self.clips = proj.resolve_clips();
                                self.scene = proj.scene;
                                if let Some(first) = self.scene.characters.first() {
                                    self.active_char_id = first.id;
                                    self.selected_bone = first.bones.first().map(|b| b.id);
                                }
                                self.dirty = true;
                                self.status_msg = Some((
                                    "Recovered unsaved session from autosave!".into(),
                                    false,
                                ));
                            }
                            self.recovery_candidate = None;
                        }
                        if ui.button("Discard").clicked() {
                            let _ = std::fs::remove_file(&rec_path);
                            self.recovery_candidate = None;
                        }
                    });
                });
        }

        if self.show_close_confirm {
            egui::Window::new("Unsaved Changes")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("You have unsaved changes. Save before closing?");
                    ui.horizontal(|ui| {
                        if ui.button("Save & Close").clicked() {
                            let path = PathBuf::from(self.project_path.trim());
                            let project = crate::project::ProjectFile::new_multi(
                                self.scene.clone(),
                                self.clips.clone(),
                                self.active_char_id,
                                self.duration,
                            );
                            if crate::project::save_project(&path, &project).is_ok() {
                                self.dirty = false;
                                self.show_close_confirm = false;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                        if ui.button("Discard & Close").clicked() {
                            self.dirty = false;
                            self.show_close_confirm = false;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_close_confirm = false;
                        }
                    });
                });
        }
    }

    pub(super) fn perform_undo(&mut self) {
        if let Some(label) = self
            .history
            .undo(&mut self.scene, &mut self.clips, self.duration)
        {
            self.sync_dirty_from_history();
            self.status_msg = Some((format!("Undo: {label}"), false));
        }
    }

    pub(super) fn perform_redo(&mut self) {
        if let Some(label) = self
            .history
            .redo(&mut self.scene, &mut self.clips, self.duration)
        {
            self.sync_dirty_from_history();
            self.status_msg = Some((format!("Redo: {label}"), false));
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let (undo_pressed, redo_pressed) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            let shift = i.modifiers.shift;
            let undo = cmd && !shift && i.key_pressed(egui::Key::Z);
            let redo = (cmd && i.key_pressed(egui::Key::Y))
                || (cmd && shift && i.key_pressed(egui::Key::Z));
            (undo, redo)
        });
        if undo_pressed {
            self.perform_undo();
        } else if redo_pressed {
            self.perform_redo();
        }
    }

    fn poll_export_status(&mut self, ctx: &egui::Context) {
        if let Ok(mut st) = self.export_status.lock() {
            if let Some(msg) = st.take() {
                self.status_msg = Some(msg);
            }
        }
        if let Ok(busy) = self.exporting.lock() {
            if *busy {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
    }

    fn advance_playback(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if !self.playing {
            self.last_tick = Some(now);
            return;
        }
        let dt = self
            .last_tick
            .map(|prev| (now - prev).as_secs_f32().min(0.1))
            .unwrap_or(0.0);
        self.last_tick = Some(now);

        self.current_time += dt;
        if self.current_time >= self.duration {
            if self.looping {
                self.current_time %= self.duration.max(0.1);
            } else {
                self.current_time = self.duration;
                self.playing = false;
            }
        }

        // Evaluate ALL characters simultaneously!
        apply_character_clips(&mut self.scene, &self.clips, self.current_time);
        ctx.request_repaint();
    }

    pub(super) fn has_any_animation(&self) -> bool {
        self.clips
            .values()
            .any(|c| !c.keyframes.is_empty() || !c.mouth_events.is_empty())
    }

    pub(super) fn active_clip(&self) -> Option<&AnimationClip> {
        self.clips.get(&self.active_char_id)
    }

    pub(super) fn active_clip_mut(&mut self) -> &mut AnimationClip {
        let dur = self.duration.max(0.5);
        let fps = self.fps;
        self.clips.entry(self.active_char_id).or_insert_with(|| {
            let mut c = AnimationClip::new("Track", dur);
            c.fps = fps;
            c
        })
    }

    pub(super) fn sync_clip_durations(&mut self) {
        let dur = self.duration.max(0.5);
        for c in self.clips.values_mut() {
            c.duration = dur;
        }
        self.current_time = self.current_time.clamp(0.0, dur);
    }

    pub(super) fn record_keyframe_now(&mut self) {
        let active_id = self.active_char_id;
        let Some(ch) = self.scene.character(active_id) else {
            return;
        };
        let kf = Keyframe::capture(ch, self.current_time, self.selected_easing);
        let dur = self.duration.max(0.5);
        let fps = self.fps;
        let clip = self.clips.entry(active_id).or_insert_with(|| {
            let mut c = AnimationClip::new("Track", dur);
            c.fps = fps;
            c
        });
        clip.duration = dur;
        let prev = clip
            .keyframes
            .iter()
            .find(|k| (k.time - kf.time).abs() < 0.025)
            .cloned();
        clip.upsert_keyframe(kf.clone());
        self.push_history(EditAction::UpsertKeyframe {
            char_id: active_id,
            prev,
            next: kf,
        });
    }

    pub(super) fn load_preset<F: FnOnce(&Character) -> AnimationClip>(&mut self, builder: F) {
        let active_id = self.active_char_id;
        if let Some(ch) = self.scene.character_mut(active_id) {
            let built = builder(ch);
            self.duration = self.duration.max(built.duration);
            built.sample_into(0.0, ch);
            self.clips.insert(active_id, built);
            self.sync_clip_durations();
            self.current_time = 0.0;
            self.playing = true;
            self.last_tick = Some(Instant::now());
        }
    }

    pub(super) fn start_export_mp4(&mut self) {
        if let Ok(mut busy) = self.exporting.lock() {
            if *busy {
                return;
            }
            *busy = true;
        }
        let (w, h) = self.export_preset.dims();
        let fps = self.fps.clamp(12.0, 60.0) as u32;
        let duration = self.duration.max(0.5);
        let out = PathBuf::from(self.export_path.trim());
        let scene = self.scene.clone();
        let clips = self.clips.clone();
        let audio = clips
            .get(&self.active_char_id)
            .and_then(|c| c.audio_path.clone())
            .or_else(|| clips.values().find_map(|c| c.audio_path.clone()));
        self.export_cancel
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let cancel_flag = Arc::clone(&self.export_cancel);
        let framing_override = self.framing_override;
        let proj_dir = PathBuf::from(self.project_path.trim())
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(PathBuf::from);
        let status = Arc::clone(&self.export_status);
        let exporting = Arc::clone(&self.exporting);
        self.status_msg = Some((
            format!("Rendering {} ({}x{})...", out.display(), w, h),
            false,
        ));

        thread::spawn(move || {
            let opts = crate::export::ExportOptions {
                project_dir: proj_dir,
                framing_override,
                cancel: Some(cancel_flag),
                ..Default::default()
            };
            let res = crate::export::export_mp4_verified(
                &scene,
                &clips,
                duration,
                audio.as_deref(),
                &out,
                &ExportConfig {
                    width: w,
                    height: h,
                    fps,
                },
                &opts,
            );
            if let Ok(mut st) = status.lock() {
                *st = Some(match res {
                    Ok(v) => (
                        format!(
                            "Verified {} frames ({:.2}s) -> {} ({}ms)",
                            v.verification.actual_frames,
                            v.verification.actual_duration_sec,
                            out.display(),
                            v.elapsed_ms
                        ),
                        false,
                    ),
                    Err(e) => (format!("Export error: {e}"), true),
                });
            }
            if let Ok(mut busy) = exporting.lock() {
                *busy = false;
            }
        });
    }
}
