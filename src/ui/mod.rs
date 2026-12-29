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
use crate::model::{demo_scene, PropKind, Scene, Vec2f};
use crate::recovery::{
    clear_recovery, default_recovery_dir, discover_recoveries, doc_id_for_path, new_doc_id,
    write_recovery_snapshot, RecoveryCandidate,
};
use crate::renderer::TextureCache;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolMode {
    Pose,
    Draw,
    Nodes,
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
    pub(super) node_drag: Option<crate::ink::NodeDrag>,
    pub(super) active_stroke_id: Option<u32>,
    pub(super) pending_drag: Option<PendingDrag>,
    pub(super) hovered_ik: Option<usize>,
    pub(super) pan: Vec2,
    pub(super) zoom: f32,

    // Grease Pencil settings
    pub(super) brush_color: [u8; 4],
    pub(super) ink: crate::ink::Ink,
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
    pub(super) action_secs: f32,
    pub(super) walk_distance: f32,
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
    pub(super) last_autosaved_state: (u64, u64),
    pub(super) autosave_interval_secs: u64,
    pub(super) pending_project_action: Option<PendingProjectAction>,
    pub(super) pending_save_as_overwrite: Option<PathBuf>,
    pub(super) show_save_as_modal: bool,
    pub(super) after_save_as_action: Option<PendingProjectAction>,
    recovery_lease: Option<crate::recovery::Lease>,
    pub(super) recovery_dir: PathBuf,
    pub(super) recovery_candidates: Vec<RecoveryCandidate>,
    pub(super) export_cancel: Arc<std::sync::atomic::AtomicBool>,
    pub(super) framing_override: Option<crate::model::FramingMode>,

    // Separated document identity & paths (prevents Save-before-Load from overwriting incoming file!)
    pub(super) doc_id: String,
    pub(super) current_project_path: Option<PathBuf>,
    pub(super) open_path_input: String,
    pub(super) save_as_path_input: String,

    // MP4 Export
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
        let rec_dir = default_recovery_dir();
        let (recovery_candidates, rec_warnings) = discover_recoveries(&rec_dir, std::process::id());
        let init_status = rec_warnings
            .into_iter()
            .next()
            .map(|w| (format!("Recovery warning: {w}"), true));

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
            node_drag: None,
            active_stroke_id: None,
            pending_drag: None,
            hovered_ik: None,
            pan: Vec2::ZERO,
            zoom: 1.0,
            brush_color: [42, 34, 48, 255],
            ink: Default::default(),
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
            action_secs: 2.,
            walk_distance: 140.,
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
            last_autosaved_state: (1, 0),
            autosave_interval_secs: 30,
            pending_project_action: None,
            pending_save_as_overwrite: None,
            show_save_as_modal: false,
            after_save_as_action: None,
            recovery_lease: None,
            recovery_dir: rec_dir,
            recovery_candidates,
            export_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            framing_override: None,
            doc_id: new_doc_id(),
            current_project_path: None,
            open_path_input: String::new(),
            save_as_path_input: "my_cartoon.cartoon.json".into(),
            export_path: "cartoon_export.mp4".into(),
            export_preset: ExportPreset::Hd720p,
            export_status: Arc::new(Mutex::new(None)),
            exporting: Arc::new(Mutex::new(false)),
            wav_path_input: String::new(),
            dialogue_input: "Namaste dosto! Aaj hum cartoon banate hain!".into(),
            new_prop_kind: PropKind::Hut,
            status_msg: init_status,
        }
    }
}

impl eframe::App for CartoonApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_export_status(ctx);
        self.handle_shortcuts(ctx);
        self.handle_close_guard(ctx);
        self.maybe_autosave();
        if self.dirty {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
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
    pub(super) fn display_doc_name(&self) -> String {
        self.current_project_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled")
            .to_string()
    }

    fn handle_close_guard(&mut self, ctx: &egui::Context) {
        if self.dirty && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.pending_project_action.is_none() {
                self.pending_project_action = Some(PendingProjectAction::CloseWindow);
            }
        }
    }

    fn maybe_autosave(&mut self) {
        let interval = self.autosave_interval_secs.max(5);
        let cur_sig = (self.history.current_state_id(), self.direct_dirty_edits);
        if self.dirty
            && cur_sig != self.last_autosaved_state
            && self.last_autosave.elapsed().as_secs() >= interval
        {
            let proj = crate::project::ProjectFile::new_multi(
                self.scene.clone(),
                self.clips.clone(),
                self.active_char_id,
                self.duration,
            );
            let display = self.display_doc_name();
            if self.recovery_lease.is_none() {
                match crate::recovery::Lease::claim(&self.recovery_dir, &self.doc_id) {
                    Ok(lease) => self.recovery_lease = Some(lease),
                    Err(e) => {
                        self.status_msg = Some((format!("Autosave unavailable: {e}"), true));
                        return;
                    }
                }
            }
            match write_recovery_snapshot(
                &self.recovery_dir,
                &self.doc_id,
                self.current_project_path.as_deref(),
                &display,
                self.saved_state_id,
                self.history.current_state_id(),
                &proj,
            ) {
                Ok(_) => {
                    self.last_autosaved_state = cur_sig;
                }
                Err(e) => {
                    self.status_msg = Some((format!("Autosave failed: {e}"), true));
                }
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
        self.last_autosaved_state = (self.saved_state_id, 0);
        self.dirty = false;
        clear_recovery(&self.recovery_dir, &self.doc_id);
        self.recovery_lease = None;
    }

    pub(super) fn mark_direct_dirty(&mut self) {
        self.direct_dirty_edits = self.direct_dirty_edits.saturating_add(1);
        self.dirty = true;
    }

    /// Saves ONLY to `current_project_path`. If the document is untitled (`None`), opens Save As
    /// dialog instead of silently overwriting any unrelated file or `open_path_input`.
    pub(super) fn save_current_document(
        &mut self,
        after_action: Option<PendingProjectAction>,
    ) -> bool {
        let Some(path) = self.current_project_path.clone() else {
            self.show_save_as_modal = true;
            self.after_save_as_action = after_action;
            return false;
        };
        let project = crate::project::ProjectFile::new_multi(
            self.scene.clone(),
            self.clips.clone(),
            self.active_char_id,
            self.duration,
        );
        match crate::project::save_project(&path, &project) {
            Ok(()) => {
                self.mark_saved();
                self.status_msg = Some((format!("Saved: {}", path.display()), false));
                true
            }
            Err(e) => {
                self.status_msg = Some((format!("Save failed: {e}"), true));
                false
            }
        }
    }

    /// Executes a validated Save As write, updating `current_project_path` and `doc_id`
    /// ONLY after atomic save succeeds.
    pub(super) fn perform_save_as(
        &mut self,
        target: PathBuf,
        allow_overwrite: bool,
    ) -> Result<(), String> {
        if target.as_os_str().is_empty() {
            return Err("Please enter a valid Save As file path.".into());
        }
        if target.exists() && !allow_overwrite {
            self.pending_save_as_overwrite = Some(target);
            return Ok(());
        }
        let project = crate::project::ProjectFile::new_multi(
            self.scene.clone(),
            self.clips.clone(),
            self.active_char_id,
            self.duration,
        );
        let mut project = project;
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let target = cwd.join(target);
        let from = self
            .current_project_path
            .as_deref()
            .and_then(|p| p.parent())
            .map(|p| cwd.join(p))
            .unwrap_or(cwd);
        let to = target.parent().ok_or("Missing destination directory")?;
        crate::portable::paths(&mut project, |path| {
            crate::portable::rebase(path, &from, to);
            Ok(())
        })?;
        crate::project::save_project(&target, &project)?;
        self.history.rebase_paths(&from, to);
        self.scene = project.scene;
        self.clips = project.character_clips;
        self.bg_path_input = self.scene.bg_image_path.clone().unwrap_or_default();
        crate::portable::rebase(&mut self.wav_path_input, &from, to);
        self.tex_cache.set_project(Some(&target));
        // Clear old recovery identity before switching to the new saved identity
        clear_recovery(&self.recovery_dir, &self.doc_id);
        self.doc_id = format!("{}-{}", doc_id_for_path(&target), new_doc_id());
        self.current_project_path = Some(target.clone());
        self.save_as_path_input = target.to_string_lossy().to_string();
        self.mark_saved();
        self.status_msg = Some((format!("Saved As: {}", target.display()), false));
        Ok(())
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
        let previous = self.doc_id.clone();
        let close = self.apply_project_action(action);
        // Invalid loads leave the original document and its recovery untouched.
        if close || self.doc_id != previous {
            clear_recovery(&self.recovery_dir, &previous);
            self.recovery_lease = None;
        }
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Executes a document-state transition and returns `true` when the OS window should close.
    pub(super) fn apply_project_action(&mut self, action: PendingProjectAction) -> bool {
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
                self.current_project_path = None;
                self.tex_cache.set_project(None);
                self.doc_id = new_doc_id();
                self.mark_saved();
                self.status_msg = Some((
                    "Created blank untitled canvas! Draw or import PNG sprites & add bones.".into(),
                    false,
                ));
                false
            }
            PendingProjectAction::LoadProject(path) => {
                match crate::project::load_project(&path) {
                    Ok(project) => {
                        self.playing = false;
                        let resolved = project.resolve_clips();
                        self.duration = project.max_duration();
                        self.scene = project.scene;
                        self.clips = resolved;
                        self.current_time = self.current_time.clamp(0.0, self.duration);
                        for ch in &mut self.scene.characters {
                            if let Some(c) = self.clips.get(&ch.id).filter(|c| !c.blocks.is_empty())
                            {
                                c.sample_into(self.current_time, ch);
                            }
                        }
                        if let Some(first) = self.scene.characters.first() {
                            self.active_char_id = first.id;
                            self.selected_bone = first.bones.first().map(|b| b.id);
                        }
                        self.bg_path_input = self.scene.bg_image_path.clone().unwrap_or_default();
                        self.current_project_path = Some(path.clone());
                        self.tex_cache.set_project(Some(&path));
                        self.save_as_path_input = path.to_string_lossy().to_string();
                        self.doc_id = format!("{}-{}", doc_id_for_path(&path), new_doc_id());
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
                false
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
                    // Demo is loaded as an independent untitled document so saving never overwrites prior project!
                    self.current_project_path = None;
                    self.tex_cache.set_project(None);
                    self.doc_id = new_doc_id();
                    self.mark_saved();
                    self.status_msg = Some((
                        "Loaded Jungle Dhaba demo as new untitled project!".into(),
                        false,
                    ));
                }
                false
            }
            PendingProjectAction::CloseWindow => {
                self.dirty = false;
                true
            }
        }
    }

    fn draw_safety_dialogs(&mut self, ctx: &egui::Context) {
        if !self.recovery_candidates.is_empty() {
            let mut action: Option<(usize, &str)> = None;
            egui::Window::new("Recovery Available")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("Abandoned unsaved session(s) found from a previous run:");
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for (idx, cand) in self.recovery_candidates.iter().enumerate() {
                                ui.group(|ui| {
                                    ui.strong(&cand.meta.display_name);
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Status: {} | Path: {}",
                                            cand.status,
                                            cand.meta
                                                .original_path
                                                .as_deref()
                                                .unwrap_or("(Untitled)")
                                        ))
                                        .small(),
                                    );
                                    if cand.original_is_newer {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(245, 194, 72),
                                            "Note: Original file on disk is newer than this recovery snapshot.",
                                        );
                                    }
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Recover").clicked() {
                                            action = Some((idx, "recover"));
                                        }
                                        if cand.original_exists
                                            && ui.small_button("Open Original").clicked()
                                        {
                                            action = Some((idx, "orig"));
                                        }
                                        if ui.small_button("Discard").clicked() {
                                            action = Some((idx, "discard"));
                                        }
                                    });
                                });
                            }
                        });
                    if ui.button("Dismiss for Now").clicked() {
                        action = Some((usize::MAX, "cancel"));
                    }
                });

            if let Some((idx, kind)) = action {
                match kind {
                    "cancel" => self.recovery_candidates.clear(),
                    "discard" => {
                        let cand = self.recovery_candidates.remove(idx);
                        if let Ok(_guard) =
                            crate::recovery::Lease::claim(&self.recovery_dir, &cand.meta.doc_id)
                        {
                            clear_recovery(&self.recovery_dir, &cand.meta.doc_id);
                        }
                    }
                    "orig" => {
                        let cand = self.recovery_candidates.remove(idx);
                        if let Some(orig) = cand.meta.original_path {
                            self.execute_project_action(
                                ctx,
                                PendingProjectAction::LoadProject(PathBuf::from(orig)),
                            );
                        }
                    }
                    "recover" => {
                        let cand = self.recovery_candidates.remove(idx);
                        let Ok(lease) =
                            crate::recovery::Lease::claim(&self.recovery_dir, &cand.meta.doc_id)
                        else {
                            self.status_msg = Some(("Recovery already in use".into(), true));
                            return;
                        };
                        match crate::project::load_project(&cand.snapshot_path) {
                            Ok(proj) => {
                                self.duration = proj.max_duration();
                                self.clips = proj.resolve_clips();
                                self.scene = proj.scene;
                                if let Some(first) = self.scene.characters.first() {
                                    self.active_char_id = first.id;
                                    self.selected_bone = first.bones.first().map(|b| b.id);
                                }
                                self.recovery_lease = Some(lease);
                                self.doc_id = cand.meta.doc_id.clone();
                                self.current_project_path =
                                    cand.meta.original_path.clone().map(PathBuf::from);
                                self.tex_cache
                                    .set_project(self.current_project_path.as_deref());
                                if let Some(ref orig) = cand.meta.original_path {
                                    self.save_as_path_input = orig.clone();
                                }
                                self.history.clear();
                                self.mark_direct_dirty();
                                self.status_msg = Some((
                                    format!(
                                        "Recovered '{}'! Remember to Save explicitly.",
                                        cand.meta.display_name
                                    ),
                                    false,
                                ));
                            }
                            Err(e) => {
                                self.status_msg = Some((
                                    format!(
                                        "Recovery snapshot invalid (current project preserved): {e}"
                                    ),
                                    true,
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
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
                    ui.label(format!(
                        "Save changes to '{}' before continuing?",
                        self.display_doc_name()
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            self.pending_project_action = None;
                            if self.save_current_document(Some(pending.clone())) {
                                self.execute_project_action(ctx, pending.clone());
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

        if self.show_save_as_modal {
            egui::Window::new("Save Project As")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("Destination (.cartoon.json):");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.save_as_path_input)
                            .desired_width(280.0),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            let target = PathBuf::from(self.save_as_path_input.trim());
                            match self.perform_save_as(target, false) {
                                Ok(()) => {
                                    if self.pending_save_as_overwrite.is_none() {
                                        self.show_save_as_modal = false;
                                        if let Some(next) = self.after_save_as_action.take() {
                                            self.execute_project_action(ctx, next);
                                        }
                                    }
                                }
                                Err(e) => {
                                    self.status_msg = Some((format!("Save As failed: {e}"), true));
                                }
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_save_as_modal = false;
                            self.after_save_as_action = None;
                        }
                    });
                });
        }

        if let Some(target) = self.pending_save_as_overwrite.clone() {
            egui::Window::new("Confirm Overwrite")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!(
                        "File already exists:\n{}\nOverwrite it?",
                        target.display()
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Overwrite").clicked() {
                            self.pending_save_as_overwrite = None;
                            match self.perform_save_as(target, true) {
                                Ok(()) => {
                                    self.show_save_as_modal = false;
                                    if let Some(next) = self.after_save_as_action.take() {
                                        self.execute_project_action(ctx, next);
                                    }
                                }
                                Err(e) => {
                                    self.status_msg =
                                        Some((format!("Overwrite failed: {e}"), true));
                                }
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            self.pending_save_as_overwrite = None;
                        }
                    });
                });
        }
    }

    fn refresh_sequence(&mut self, d: f32) {
        self.duration = d;
        self.playing = false;
        self.current_time = self.current_time.min(d);
        crate::export::apply_character_clips(&mut self.scene, &self.clips, self.current_time);
    }
    pub(super) fn perform_undo(&mut self) {
        let duration = self.history.sequence_duration(false);
        if let Some(label) = self
            .history
            .undo(&mut self.scene, &mut self.clips, self.duration)
        {
            if let Some(d) = duration {
                self.refresh_sequence(d);
            }
            self.sync_dirty_from_history();
            self.status_msg = Some((format!("Undo: {label}"), false));
        }
    }

    pub(super) fn perform_redo(&mut self) {
        let duration = self.history.sequence_duration(true);
        if let Some(label) = self
            .history
            .redo(&mut self.scene, &mut self.clips, self.duration)
        {
            if let Some(d) = duration {
                self.refresh_sequence(d);
            }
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
        let proj_dir = self
            .current_project_path
            .as_ref()
            .and_then(|p| p.parent())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::preset_chintu;
    use crate::project::{load_project, save_project, ProjectFile};
    use std::fs;

    fn isolated_app(rec_dir: PathBuf) -> CartoonApp {
        CartoonApp {
            recovery_dir: rec_dir,
            recovery_candidates: Vec::new(),
            autosave_interval_secs: 5,
            ..Default::default()
        }
    }

    fn make_project_file(name: &str) -> ProjectFile {
        let mut s = demo_scene();
        s.name = name.into();
        ProjectFile::new(s, AnimationClip::new("Clip", 2.0))
    }

    #[test]
    fn robu_preview_save_as_and_session_isolation() {
        let root = std::env::temp_dir().join(new_doc_id());
        let src = crate::fixtures::generate_robu_fixture(&root.join("robu")).unwrap();
        let mut app = isolated_app(root.join("recovery"));
        let mut other = isolated_app(root.join("recovery"));
        for editor in [&mut app, &mut other] {
            editor.apply_project_action(PendingProjectAction::LoadProject(src.clone()));
            editor.mark_direct_dirty();
            editor.last_autosave = Instant::now() - std::time::Duration::from_secs(60);
            editor.maybe_autosave();
        }
        assert_ne!(app.doc_id, other.doc_id);
        assert!(discover_recoveries(&app.recovery_dir, u32::MAX)
            .0
            .is_empty());
        drop(other);
        assert_eq!(discover_recoveries(&app.recovery_dir, u32::MAX).0.len(), 1);
        let ctx = egui::Context::default();
        for sp in &app.scene.sprites {
            assert!(app.tex_cache.get_or_load(&ctx, &sp.path).is_some());
        }
        let dest = root.join("copy/project.cartoon.json");
        app.perform_save_as(dest.clone(), false).unwrap();
        let loaded = load_project(&dest).unwrap();
        for sp in loaded.scene.sprites {
            assert!(dest.parent().unwrap().join(&sp.path).is_file());
            assert!(app.tex_cache.get_or_load(&ctx, &sp.path).is_some());
        }
        assert_eq!(discover_recoveries(&app.recovery_dir, u32::MAX).0.len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn overwrite_protection_matrix_preserves_project_files() {
        let dir = std::env::temp_dir().join("cm_overwrite_matrix_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rec_dir = dir.join("recovery");
        let path_a = dir.join("project_a.cartoon.json");
        let path_b = dir.join("project_b.cartoon.json");
        let path_c = dir.join("project_c.cartoon.json");
        let path_bad = dir.join("corrupt_b.cartoon.json");
        let media_path = dir.join("hero_sprite.png");

        save_project(&path_a, &make_project_file("ProjectA")).unwrap();
        save_project(&path_b, &make_project_file("ProjectB")).unwrap();
        fs::write(&path_bad, "{not valid json").unwrap();
        fs::write(&media_path, b"FAKE_PNG_BYTES").unwrap();

        let orig_b_bytes = fs::read(&path_b).unwrap();
        let orig_media_bytes = fs::read(&media_path).unwrap();

        let mut app = isolated_app(rec_dir);
        app.apply_project_action(PendingProjectAction::LoadProject(path_a.clone()));
        assert_eq!(app.scene.name, "ProjectA");
        assert!(!app.dirty);

        // 1. A -> edit open_path_input to B -> Save => MUST save ONLY A, NEVER B!
        app.open_path_input = path_b.to_string_lossy().to_string();
        app.scene.name = "ProjectA_Edited".into();
        app.mark_direct_dirty();
        assert!(app.save_current_document(None));
        assert_eq!(load_project(&path_a).unwrap().scene.name, "ProjectA_Edited");
        assert_eq!(fs::read(&path_b).unwrap(), orig_b_bytes);

        // 2. A edited -> Open B -> Save (via Save + Load sequence) => saves A, preserves B, loads B
        app.scene.name = "ProjectA_BeforeOpenB".into();
        app.mark_direct_dirty();
        assert!(app.save_current_document(Some(PendingProjectAction::LoadProject(path_b.clone()))));
        assert_eq!(
            load_project(&path_a).unwrap().scene.name,
            "ProjectA_BeforeOpenB"
        );
        assert_eq!(fs::read(&path_b).unwrap(), orig_b_bytes);
        app.apply_project_action(PendingProjectAction::LoadProject(path_b.clone()));
        assert_eq!(app.scene.name, "ProjectB");
        assert!(!app.dirty);

        // 3. A edited -> Open corrupt B => preserves active A and dirty state
        app.apply_project_action(PendingProjectAction::LoadProject(path_a.clone()));
        app.scene.name = "ProjectA_StillAlive".into();
        app.mark_direct_dirty();
        app.apply_project_action(PendingProjectAction::LoadProject(path_bad));
        assert_eq!(app.scene.name, "ProjectA_StillAlive");
        assert!(app.dirty);
        assert_eq!(app.current_project_path.as_deref(), Some(path_a.as_path()));

        // 4. A -> New Blank => clears current_project_path so Save prompts Save As instead of overwriting A
        let orig_a_bytes = fs::read(&path_a).unwrap();
        app.apply_project_action(PendingProjectAction::NewBlank);
        assert!(app.current_project_path.is_none());
        app.mark_direct_dirty();
        assert!(!app.save_current_document(None));
        assert!(app.show_save_as_modal);
        assert_eq!(fs::read(&path_a).unwrap(), orig_a_bytes);
        app.show_save_as_modal = false;

        // 5. A -> Load Demo => independent untitled doc, never inherits A's path
        app.apply_project_action(PendingProjectAction::LoadProject(path_a.clone()));
        app.apply_project_action(PendingProjectAction::LoadDemoJungleDhaba);
        assert!(app.current_project_path.is_none());
        assert_eq!(fs::read(&path_a).unwrap(), orig_a_bytes);

        // 6. Save As existing B without overwrite confirmation => sets pending confirmation, keeps B untouched
        app.apply_project_action(PendingProjectAction::LoadProject(path_a.clone()));
        app.perform_save_as(path_b.clone(), false).unwrap();
        assert_eq!(
            app.pending_save_as_overwrite.as_deref(),
            Some(path_b.as_path())
        );
        assert_eq!(fs::read(&path_b).unwrap(), orig_b_bytes);
        app.pending_save_as_overwrite = None;

        // 7. Save As C => preserves A and creates C, switches current path to C
        app.scene.name = "ProjectC_Copy".into();
        app.perform_save_as(path_c.clone(), false).unwrap();
        assert_eq!(load_project(&path_c).unwrap().scene.name, "ProjectC_Copy");
        assert_eq!(fs::read(&path_a).unwrap(), orig_a_bytes);
        assert_eq!(app.current_project_path.as_deref(), Some(path_c.as_path()));

        // 8. Save As media asset path => rejected, PNG untouched
        assert!(app.perform_save_as(media_path.clone(), true).is_err());
        assert_eq!(fs::read(&media_path).unwrap(), orig_media_bytes);

        // 9. Save failure (directory path) preserves dirty state and A
        app.apply_project_action(PendingProjectAction::LoadProject(path_a.clone()));
        app.current_project_path = Some(dir.clone());
        app.mark_direct_dirty();
        assert!(!app.save_current_document(None));
        assert!(app.dirty);
        assert_eq!(fs::read(&path_a).unwrap(), orig_a_bytes);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dirty_state_tracks_direct_and_undoable_edits_accurately() {
        let dir = std::env::temp_dir().join("cm_dirty_tracking_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rec_dir = dir.join("recovery");
        let path_a = dir.join("dirty_a.cartoon.json");

        let mut app = isolated_app(rec_dir);
        app.perform_save_as(path_a.clone(), true).unwrap();
        assert!(!app.dirty);

        // Reproduced desktop bug: toggling show_builtin_shapes must mark dirty & persist on save
        app.scene.show_builtin_shapes = false;
        app.mark_direct_dirty();
        assert!(app.dirty);
        assert!(app.save_current_document(None));
        assert!(!app.dirty);
        assert!(!load_project(&path_a).unwrap().scene.show_builtin_shapes);

        // Undoable AddCharacter -> Undo restores clean state
        let ch = preset_chintu(99, Vec2f::new(10.0, 20.0));
        app.scene.characters.push(ch.clone());
        app.push_history(EditAction::AddCharacter { character: ch });
        assert!(app.dirty);
        app.perform_undo();
        assert!(
            !app.dirty,
            "Undoing back to exact saved state must clear dirty"
        );

        // Direct edit + undoable edit: undoing history must NOT clear direct edit!
        app.scene.camera.zoom = 1.4;
        app.mark_direct_dirty();
        let ch2 = preset_chintu(100, Vec2f::new(0.0, 0.0));
        app.scene.characters.push(ch2.clone());
        app.push_history(EditAction::AddCharacter { character: ch2 });
        app.perform_undo();
        assert!(
            app.dirty,
            "Direct edit remains unsaved after undoing unrelated history"
        );

        // Autosave writes recovery snapshot but MUST NOT clear dirty!
        app.last_autosave = Instant::now() - std::time::Duration::from_secs(60);
        app.maybe_autosave();
        assert!(app.dirty, "Autosave must never mark explicit project clean");
        assert!(discover_recoveries(&app.recovery_dir, u32::MAX)
            .0
            .is_empty());
        app.recovery_lease = None; // Simulate the writer exiting before a restart.
        let (found, _) = discover_recoveries(&app.recovery_dir, u32::MAX);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].meta.doc_id, app.doc_id);

        // Explicit save clears dirty and removes recovery snapshot
        assert!(app.save_current_document(None));
        assert!(!app.dirty);
        let (after_save, _) = discover_recoveries(&app.recovery_dir, u32::MAX);
        assert!(after_save.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
