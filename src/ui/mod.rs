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

/// Destructive project replacement operation guarded by the unified unsaved-work dialog.
#[derive(Debug, Clone)]
pub(super) enum PendingProjectAction {
    NewBlank,
    LoadProject(PathBuf),
    LoadDemoJungleDhaba,
    CloseWindow,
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

    // Undo / Redo history & unique state-ID revision safety
    pub(super) history: History,
    pub(super) dirty: bool,
    pub(super) saved_state_id: u64,
    pub(super) direct_dirty_edits: u64,
    pub(super) last_autosave: Instant,
    pub(super) autosave_interval_secs: u64,
    pub(super) pending_project_action: Option<PendingProjectAction>,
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
            saved_state_id: 1,
            direct_dirty_edits: 0,
            last_autosave: Instant::now(),
            autosave_interval_secs: 30,
            pending_project_action: None,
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
            // Only open once (repeated Alt+F4 / close clicks do not stack duplicate dialogs).
            if self.pending_project_action.is_none() {
                self.pending_project_action = Some(PendingProjectAction::CloseWindow);
            }
        }
    }

    fn maybe_autosave(&mut self) {
        let interval = self.autosave_interval_secs.max(5);
        if self.dirty && self.last_autosave.elapsed().as_secs() >= interval {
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
            // Autosave NEVER clears `self.dirty`! Only an explicit Save marks clean.
            self.last_autosave = Instant::now();
        }
    }

    pub(super) fn push_history(&mut self, action: EditAction) {
        self.history.push(action);
        self.sync_dirty_from_history();
    }

    pub(super) fn sync_dirty_from_history(&mut self) {
        self.dirty =
            self.direct_dirty_edits > 0 || self.history.current_state_id() != self.saved_state_id;
    }

    pub(super) fn mark_saved(&mut self) {
        self.saved_state_id = self.history.current_state_id();
        self.direct_dirty_edits = 0;
        self.dirty = false;
    }

    pub(super) fn mark_direct_dirty(&mut self) {
        self.direct_dirty_edits = self.direct_dirty_edits.saturating_add(1);
        self.dirty = true;
    }

    pub(super) fn request_project_action(
        &mut self,
        ctx: &egui::Context,
        action: PendingProjectAction,
    ) {
        if self.dirty {
            self.pending_project_action = Some(action);
        } else {
            self.execute_project_action(ctx, action);
        }
    }

    pub(super) fn execute_project_action(
        &mut self,
        ctx: &egui::Context,
        action: PendingProjectAction,
    ) {
        match action {
            PendingProjectAction::NewBlank => {
                self.playing = false;
                self.scene = crate::model::blank_scene();
                self.active_char_id = 1;
                self.selected_bone = Some(1);
                self.selected_sprite = None;
                self.clips = BTreeMap::new();
                self.duration = 4.0;
                self.current_time = 0.0;
                self.pan = Vec2::ZERO;
                self.zoom = 1.0;
                self.history.clear();
                self.mark_saved();
                self.status_msg = Some((
                    "Created blank canvas! Draw or import PNG sprites & add bones.".into(),
                    false,
                ));
            }
            PendingProjectAction::LoadProject(path) => {
                // Validate into a temporary `ProjectFile` first so corrupt files NEVER destroy open work!
                match crate::project::load_project(&path) {
                    Ok(project) => {
                        self.playing = false;
                        let resolved = project.resolve_clips();
                        self.duration = project.max_duration();
                        self.scene = project.scene;
                        self.clips = resolved;
                        self.current_time = self.current_time.clamp(0.0, self.duration);
                        if let Some(first) = self.scene.characters.first() {
                            self.active_char_id = first.id;
                            self.selected_bone = first.bones.first().map(|b| b.id);
                        }
                        self.bg_path_input = self.scene.bg_image_path.clone().unwrap_or_default();
                        self.project_path = path.to_string_lossy().to_string();
                        self.history.clear();
                        self.mark_saved();
                        let total_keys: usize =
                            self.clips.values().map(|c| c.keyframes.len()).sum();
                        self.status_msg = Some((
                            format!("Loaded: {} ({} keys)", path.display(), total_keys),
                            false,
                        ));
                    }
                    Err(e) => {
                        self.status_msg = Some((
                            format!("Load failed (current project preserved): {e}"),
                            true,
                        ));
                    }
                }
            }
            PendingProjectAction::LoadDemoJungleDhaba => {
                let st = crate::demos::demo_jungle_dhaba_story();
                if let Some(shot) = st.shots.into_iter().next() {
                    self.playing = false;
                    self.scene = shot.scene;
                    self.clips = shot.character_clips;
                    self.duration = shot.duration.max(0.5);
                    self.active_char_id = self.scene.characters.first().map(|c| c.id).unwrap_or(1);
                    self.current_time = 0.0;
                    self.history.clear();
                    self.mark_saved();
                    self.status_msg =
                        Some(("Loaded multi-character Jungle Dhaba scene!".into(), false));
                }
            }
            PendingProjectAction::CloseWindow => {
                self.dirty = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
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
                            match crate::project::load_project(&rec_path) {
                                Ok(proj) => {
                                    self.duration = proj.max_duration();
                                    self.clips = proj.resolve_clips();
                                    self.scene = proj.scene;
                                    if let Some(first) = self.scene.characters.first() {
                                        self.active_char_id = first.id;
                                        self.selected_bone = first.bones.first().map(|b| b.id);
                                    }
                                    self.history.clear();
                                    // Recovered session is unsaved until explicit Save!
                                    self.mark_direct_dirty();
                                    self.status_msg = Some((
                                        "Recovered unsaved session from autosave! Remember to Save.".into(),
                                        false,
                                    ));
                                }
                                Err(e) => {
                                    self.status_msg = Some((
                                        format!("Recovery file is invalid (current project preserved): {e}"),
                                        true,
                                    ));
                                }
                            }
                            self.recovery_candidate = None;
                        }
                        if ui.button("Discard").clicked() {
                            let _ = std::fs::remove_file(&rec_path);
                            self.recovery_candidate = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.recovery_candidate = None;
                        }
                    });
                });
        }

        if let Some(pending) = self.pending_project_action.clone() {
            let prompt_title = match &pending {
                PendingProjectAction::NewBlank => "Unsaved Changes — New Blank",
                PendingProjectAction::LoadProject(_) => "Unsaved Changes — Load Project",
                PendingProjectAction::LoadDemoJungleDhaba => "Unsaved Changes — Load Demo",
                PendingProjectAction::CloseWindow => "Unsaved Changes — Exit",
            };
            egui::Window::new(prompt_title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("You have unsaved changes. Save before continuing?");
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            let path = PathBuf::from(self.project_path.trim());
                            let project = crate::project::ProjectFile::new_multi(
                                self.scene.clone(),
                                self.clips.clone(),
                                self.active_char_id,
                                self.duration,
                            );
                            match crate::project::save_project(&path, &project) {
                                Ok(()) => {
                                    self.mark_saved();
                                    self.pending_project_action = None;
                                    self.execute_project_action(ctx, pending.clone());
                                }
                                Err(e) => {
                                    // NEVER continue with destructive action after a failed save!
                                    self.status_msg = Some((
                                        format!("Save failed — action cancelled to protect your work: {e}"),
                                        true,
                                    ));
                                    self.pending_project_action = None;
                                }
                            }
                        }
                        if ui.button("Discard").clicked() {
                            self.pending_project_action = None;
                            self.execute_project_action(ctx, pending.clone());
                        }
                        if ui.button("Cancel").clicked() {
                            self.pending_project_action = None;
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
