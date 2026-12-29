use std::path::PathBuf;

use eframe::egui::{self, Color32, Vec2};

use crate::model::PlaceKind;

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
                ui.selectable_value(&mut self.tool_mode, ToolMode::Nodes, "Nodes");
                ui.selectable_value(&mut self.tool_mode, ToolMode::Erase, "Erase");
                ui.selectable_value(&mut self.tool_mode, ToolMode::MoveSprite, "Move Sprite");

                if self.tool_mode == ToolMode::Draw {
                    ui.separator();
                    ui.color_edit_button_srgba_unmultiplied(&mut self.brush_color);
                    ui.add(egui::Slider::new(&mut self.brush_size, 1.5..=28.0).text("Size"));
                    ui.menu_button("Ink", |ui| {
                        use crate::ink::{Cap, Join, Path};
                        let s = &mut self.ink;
                        ui.horizontal(|ui| {
                            for v in [Path::Line, Path::Smooth, Path::Quadratic, Path::Cubic] {
                                ui.selectable_value(&mut s.path, v, format!("{v:?}"));
                            }
                        });
                        if s.path == Path::Smooth {
                            ui.add(egui::Slider::new(&mut s.smoothing, 0.0..=1.).text("Smoothing"));
                        }
                        ui.checkbox(&mut s.closed, "Closed path");
                        if !s.closed {
                            ui.horizontal(|ui| {
                                ui.label("Caps");
                                for v in [Cap::Round, Cap::Butt, Cap::Square] {
                                    ui.selectable_value(&mut s.cap, v, format!("{v:?}"));
                                }
                            });
                            ui.add(egui::Slider::new(&mut s.start, 0.0..=2.).text("Start width ×"));
                            ui.add(egui::Slider::new(&mut s.end, 0.0..=2.).text("End width ×"));
                        }
                        ui.horizontal(|ui| {
                            ui.label("Joins");
                            for v in [Join::Round, Join::Bevel, Join::Miter] {
                                ui.selectable_value(&mut s.join, v, format!("{v:?}"));
                            }
                        });
                        if s.join == Join::Miter {
                            ui.add(egui::Slider::new(&mut s.limit, 1.0..=16.).text("Miter limit"));
                        }
                        if ui.button("Reset ink").clicked() {
                            *s = Default::default();
                        }
                    });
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
                    self.request_project_action(ctx, super::PendingProjectAction::NewBlank);
                }
                if ui.button("Reset Pose").clicked() {
                    self.playing = false;
                    let active_id = self.active_char_id;
                    let mut changed = false;
                    if let Some(ch) = self.scene.character_mut(active_id) {
                        let before_root = ch.root_position;
                        let before_mouth = ch.mouth_shape;
                        let before_blink = ch.blinking;
                        let before_bones: Vec<(
                            u32,
                            crate::model::Vec2f,
                            f32,
                            crate::model::Vec2f,
                        )> = ch
                            .bones
                            .iter()
                            .map(|b| (b.id, b.local.position, b.local.rotation, b.local.scale))
                            .collect();
                        ch.reset_pose();
                        changed =
                            ch.root_position != before_root
                                || ch.mouth_shape != before_mouth
                                || ch.blinking != before_blink
                                || ch.bones.iter().zip(before_bones.iter()).any(
                                    |(b, (_, p, r, s))| {
                                        b.local.position != *p
                                            || (b.local.rotation - *r).abs() > 1e-6
                                            || b.local.scale != *s
                                    },
                                );
                    }
                    if changed {
                        self.mark_direct_dirty();
                    }
                    self.pan = Vec2::ZERO;
                    self.zoom = 1.0;
                }
            });

            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let doc_label = format!(
                    "Doc: {}{}",
                    self.display_doc_name(),
                    if self.dirty { "*" } else { "" }
                );
                if self.dirty {
                    ui.colored_label(Color32::from_rgb(245, 194, 72), doc_label);
                } else {
                    ui.label(doc_label);
                }
                if ui.button("Save").clicked() {
                    self.save_current_document(None);
                }
                if ui.button("Save As").clicked() {
                    if self.save_as_path_input.trim().is_empty() {
                        self.save_as_path_input = "my_cartoon.cartoon.json".into();
                    }
                    self.after_save_as_action = None;
                    self.show_save_as_modal = true;
                }

                ui.separator();
                ui.label("Open:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.open_path_input)
                        .desired_width(155.0)
                        .hint_text("other.cartoon.json"),
                );
                if ui.button("Load").clicked() {
                    let trimmed = self.open_path_input.trim();
                    if trimmed.is_empty() {
                        self.status_msg = Some(("Enter a project file path to open.".into(), true));
                    } else {
                        let path = PathBuf::from(trimmed);
                        self.request_project_action(
                            ctx,
                            super::PendingProjectAction::LoadProject(path),
                        );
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
                    let pdir = self
                        .current_project_path
                        .as_ref()
                        .and_then(|p| p.parent())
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
