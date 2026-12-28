use std::collections::BTreeMap;
use std::path::PathBuf;

use eframe::egui::{self, Color32, Vec2};

use crate::model::{blank_scene, PlaceKind};
use crate::project::{load_project, save_project, ProjectFile};

use super::{CartoonApp, ExportPreset, ToolMode};

impl CartoonApp {
    pub(super) fn top_bar(&mut self, ctx: &egui::Context) {
        let is_exporting = self.exporting.lock().map(|b| *b).unwrap_or(false);

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Cartoon Studio");
                ui.separator();

                ui.selectable_value(&mut self.tool_mode, ToolMode::Pose, "Pose / IK");
                ui.selectable_value(&mut self.tool_mode, ToolMode::Draw, "Draw");
                ui.selectable_value(&mut self.tool_mode, ToolMode::Erase, "Erase");
                ui.selectable_value(&mut self.tool_mode, ToolMode::MoveSprite, "Move Sprite");

                if self.tool_mode == ToolMode::Draw {
                    ui.separator();
                    ui.color_edit_button_srgba_unmultiplied(&mut self.brush_color);
                    ui.add(egui::Slider::new(&mut self.brush_size, 1.5..=28.0).text("Size"));
                    ui.checkbox(&mut self.draw_on_selected_bone, "Attach to Bone");
                }

                ui.separator();
                if ui
                    .add_enabled(self.history.can_undo(), egui::Button::new("↶ Undo"))
                    .clicked()
                {
                    self.perform_undo();
                }
                if ui
                    .add_enabled(self.history.can_redo(), egui::Button::new("↷ Redo"))
                    .clicked()
                {
                    self.perform_redo();
                }

                ui.separator();
                ui.checkbox(&mut self.show_bones, "Bones");
                ui.checkbox(&mut self.show_detail_bones, "206")
                    .on_hover_text("Show all 206 anatomical skeleton bones on canvas");
                ui.checkbox(&mut self.show_ik, "IK");

                if ui.button("New Blank").clicked() {
                    self.playing = false;
                    self.scene = blank_scene();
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
                if ui.button("Reset Pose").clicked() {
                    self.playing = false;
                    let active_id = self.active_char_id;
                    if let Some(ch) = self.scene.character_mut(active_id) {
                        ch.reset_pose();
                    }
                    self.pan = Vec2::ZERO;
                    self.zoom = 1.0;
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label(if self.dirty { "Project*:" } else { "Project:" });
                ui.add(
                    egui::TextEdit::singleline(&mut self.project_path)
                        .desired_width(175.0)
                        .hint_text("project.cartoon.json"),
                );
                if ui.button("Save").clicked() {
                    let path = PathBuf::from(self.project_path.trim());
                    let project = ProjectFile::new_multi(
                        self.scene.clone(),
                        self.clips.clone(),
                        self.active_char_id,
                        self.duration,
                    );
                    self.status_msg = Some(match save_project(&path, &project) {
                        Ok(()) => {
                            self.mark_saved();
                            (format!("Saved: {}", path.display()), false)
                        }
                        Err(e) => (e, true),
                    });
                }
                if ui.button("Load").clicked() {
                    let path = PathBuf::from(self.project_path.trim());
                    match load_project(&path) {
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
                            self.bg_path_input =
                                self.scene.bg_image_path.clone().unwrap_or_default();
                            self.history.clear();
                            self.mark_saved();
                            let total_keys: usize =
                                self.clips.values().map(|c| c.keyframes.len()).sum();
                            self.status_msg = Some((
                                format!("Loaded: {} ({} keys)", path.display(), total_keys),
                                false,
                            ));
                        }
                        Err(e) => self.status_msg = Some((e, true)),
                    }
                }

                ui.separator();
                ui.label("Place:");
                let mut place = self.scene.place;
                egui::ComboBox::from_id_salt("place_selector")
                    .width(98.0)
                    .selected_text(place.label())
                    .show_ui(ui, |ui| {
                        for &p in PlaceKind::ALL {
                            if ui.selectable_value(&mut place, p, p.label()).changed() {
                                let before_place = self.scene.place;
                                let before_bg = self.scene.bg_image_path.clone();
                                self.scene.apply_place(place);
                                self.push_history(crate::history::EditAction::ScenePlace {
                                    before_place,
                                    after_place: place,
                                    before_bg: before_bg.clone(),
                                    after_bg: before_bg,
                                });
                            }
                        }
                    });
                if ui.small_button("Check Assets").clicked() {
                    let pdir = PathBuf::from(self.project_path.trim())
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(PathBuf::from);
                    let rep = crate::assets::validate_scene_assets(
                        &self.scene,
                        &self.clips,
                        pdir.as_deref(),
                    );
                    self.status_msg = Some((rep.summary(), rep.has_blocking_errors()));
                }

                ui.separator();
                ui.label("MP4:");
                ui.add(egui::TextEdit::singleline(&mut self.export_path).desired_width(135.0));
                egui::ComboBox::from_id_salt("export_preset")
                    .width(92.0)
                    .selected_text(self.export_preset.label())
                    .show_ui(ui, |ui| {
                        for p in [
                            ExportPreset::Hd720p,
                            ExportPreset::FullHd1080p,
                            ExportPreset::VerticalShorts,
                        ] {
                            ui.selectable_value(&mut self.export_preset, p, p.label());
                        }
                    });
                if ui
                    .add_enabled(
                        !is_exporting,
                        egui::Button::new(if is_exporting {
                            "Rendering..."
                        } else {
                            "Export MP4"
                        }),
                    )
                    .clicked()
                {
                    self.start_export_mp4();
                }

                if let Some((ref msg, is_err)) = self.status_msg {
                    let color = if is_err {
                        Color32::from_rgb(235, 96, 84)
                    } else {
                        Color32::from_rgb(76, 186, 118)
                    };
                    ui.separator();
                    ui.colored_label(color, msg);
                }
            });
        });
    }
}
