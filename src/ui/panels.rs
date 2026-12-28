use std::path::PathBuf;

use eframe::egui;

use crate::history::EditAction;
use crate::lipsync::{analyze_wav_lipsync, generate_text_lipsync};
use crate::mesh2d::{auto_bind_weights, SpriteMesh};
use crate::model::{
    preset_chintu, preset_dada, preset_meera, preset_raju, preset_ramesh, preset_sita, ColorRgba,
    Expression, HairStyle, MouthShape, OutfitKind, Prop, PropKind, SpriteLayer, Vec2f,
};
use crate::sprites::load_rgba_image;

use super::{CartoonApp, LeftTab, RightTab};

impl CartoonApp {
    pub(super) fn left_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("left_panel")
            .default_width(245.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.left_tab, LeftTab::Layers, "Layers / Art");
                    ui.selectable_value(&mut self.left_tab, LeftTab::Rig, "Rig / Bones");
                });
                ui.separator();

                match self.left_tab {
                    LeftTab::Layers => self.left_layers_tab(ctx, ui),
                    LeftTab::Rig => self.left_rig_tab(ui),
                }
            });
    }

    fn left_layers_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong("Background Image (PNG / JPG)");
            ui.add(
                egui::TextEdit::singleline(&mut self.bg_path_input).hint_text("C:\\art\\bg.png"),
            );
            ui.horizontal(|ui| {
                if ui.small_button("Set BG").clicked() {
                    let p = self.bg_path_input.trim().to_string();
                    if p.is_empty() {
                        if self.scene.bg_image_path.take().is_some() {
                            self.mark_direct_dirty();
                        }
                    } else if self.tex_cache.get_or_load(ctx, &p).is_some() {
                        if self.scene.bg_image_path.as_deref() != Some(p.as_str()) {
                            self.scene.bg_image_path = Some(p.clone());
                            self.mark_direct_dirty();
                        }
                        self.status_msg = Some((format!("BG loaded: {p}"), false));
                    } else {
                        self.status_msg = Some((format!("Could not load image: {p}"), true));
                    }
                }
                if ui.small_button("Clear BG").clicked() {
                    if self.scene.bg_image_path.take().is_some() {
                        self.mark_direct_dirty();
                    }
                    self.bg_path_input.clear();
                }
            });

            ui.add_space(8.0);
            ui.separator();

            ui.strong("Imported Sprites / Cutouts");
            ui.add(
                egui::TextEdit::singleline(&mut self.sprite_path_input)
                    .hint_text("C:\\art\\head.png"),
            );
            ui.checkbox(&mut self.attach_sprite_to_bone, "Attach to Selected Bone");
            if ui.small_button("+ Import PNG Sprite").clicked() {
                let p = self.sprite_path_input.trim().to_string();
                if self.tex_cache.get_or_load(ctx, &p).is_some() {
                    let id = self.scene.next_sprite_id();
                    let name = PathBuf::from(&p)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Sprite")
                        .to_string();
                    let (cid, bid) = if self.attach_sprite_to_bone {
                        (Some(self.active_char_id), self.selected_bone)
                    } else {
                        (None, None)
                    };
                    let sp = SpriteLayer {
                        id,
                        name,
                        path: p,
                        bone_id: bid,
                        character_id: cid,
                        offset: Vec2f::ZERO,
                        rotation: 0.0,
                        scale: 0.5,
                        flip_x: false,
                        opacity: 1.0,
                        visible: true,
                        z_order: id as i32,
                        mesh: None,
                    };
                    self.scene.sprites.push(sp.clone());
                    self.push_history(EditAction::AddSprite { sprite: sp });
                    self.selected_sprite = Some(id);
                    self.right_tab = RightTab::Sprite;
                    self.status_msg = Some(("Imported PNG sprite!".into(), false));
                } else {
                    self.status_msg = Some((format!("Could not load sprite: {p}"), true));
                }
            }

            let mut remove_sprite: Option<usize> = None;
            let mut sprite_vis_changed = false;
            for (idx, sp) in self.scene.sprites.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    sprite_vis_changed |= ui.checkbox(&mut sp.visible, "").changed();
                    let sel = self.selected_sprite == Some(sp.id);
                    let tag = if sp.bone_id.is_some() { "🦴" } else { "🖼" };
                    if ui
                        .selectable_label(sel, format!("{tag} {}", sp.name))
                        .clicked()
                    {
                        self.selected_sprite = Some(sp.id);
                        self.right_tab = RightTab::Sprite;
                    }
                    if ui.small_button("✕").clicked() {
                        remove_sprite = Some(idx);
                    }
                });
            }
            if sprite_vis_changed {
                self.mark_direct_dirty();
            }
            if let Some(idx) = remove_sprite {
                let removed = self.scene.sprites.remove(idx);
                if self.selected_sprite == Some(removed.id) {
                    self.selected_sprite = None;
                }
                self.push_history(EditAction::DeleteSprite {
                    index: idx,
                    sprite: removed,
                });
            }

            ui.add_space(8.0);
            ui.separator();

            ui.strong(format!("Drawings ({} strokes)", self.scene.strokes.len()));
            ui.horizontal(|ui| {
                if ui.small_button("Undo").clicked() {
                    self.perform_undo();
                }
                if ui.small_button("Clear All").clicked() && !self.scene.strokes.is_empty() {
                    let removed: Vec<(usize, _)> =
                        self.scene.strokes.drain(..).enumerate().collect();
                    self.push_history(EditAction::EraseStrokes { removed });
                }
            });

            ui.add_space(8.0);
            ui.separator();

            if ui
                .checkbox(
                    &mut self.scene.show_builtin_shapes,
                    "Show Built-in Body Shapes",
                )
                .changed()
            {
                self.mark_direct_dirty();
            }
            ui.strong("Characters / Rigs");
            let mut remove_char: Option<u32> = None;
            for ch in &self.scene.characters {
                ui.horizontal(|ui| {
                    let active = self.active_char_id == ch.id;
                    let key_count = self
                        .clips
                        .get(&ch.id)
                        .map(|c| c.keyframes.len())
                        .unwrap_or(0);
                    let label = if key_count > 0 {
                        format!("👤 {} ({}k)", ch.name, key_count)
                    } else {
                        format!("👤 {}", ch.name)
                    };
                    if ui.selectable_label(active, label).clicked() {
                        self.active_char_id = ch.id;
                        self.selected_bone = ch.bones.first().map(|b| b.id);
                    }
                    if self.scene.characters.len() > 1 && ui.small_button("✕").clicked() {
                        remove_char = Some(ch.id);
                    }
                });
            }
            if let Some(id) = remove_char {
                if let Some(idx) = self.scene.characters.iter().position(|c| c.id == id) {
                    let character = self.scene.characters.remove(idx);
                    let removed_clip = self.clips.remove(&id);
                    self.push_history(EditAction::DeleteCharacter {
                        index: idx,
                        character,
                        removed_clip,
                    });
                    if self.active_char_id == id {
                        self.active_char_id =
                            self.scene.characters.first().map(|c| c.id).unwrap_or(1);
                    }
                }
            }

            ui.horizontal_wrapped(|ui| {
                let mut added_char = None;
                if ui.small_button("+ Chintu").clicked() {
                    let id = self.scene.next_character_id();
                    added_char = Some(preset_chintu(id, Vec2f::new(0.0, 45.0)));
                }
                if ui.small_button("+ Meera").clicked() {
                    let id = self.scene.next_character_id();
                    let mut m = preset_meera(id, Vec2f::new(130.0, 45.0));
                    m.flip_x = true;
                    added_char = Some(m);
                }
                if ui.small_button("+ Raju").clicked() {
                    let id = self.scene.next_character_id();
                    added_char = Some(preset_raju(id, Vec2f::new(-130.0, 45.0)));
                }
                if ui.small_button("+ Ramesh").clicked() {
                    let id = self.scene.next_character_id();
                    added_char = Some(preset_ramesh(id, Vec2f::new(-20.0, 46.0)));
                }
                if ui.small_button("+ Sita").clicked() {
                    let id = self.scene.next_character_id();
                    let mut s = preset_sita(id, Vec2f::new(140.0, 52.0));
                    s.flip_x = true;
                    added_char = Some(s);
                }
                if ui.small_button("+ Dada").clicked() {
                    let id = self.scene.next_character_id();
                    let mut d = preset_dada(id, Vec2f::new(260.0, 56.0));
                    d.flip_x = true;
                    added_char = Some(d);
                }
                if let Some(ch) = added_char {
                    self.active_char_id = ch.id;
                    self.scene.characters.push(ch.clone());
                    self.push_history(EditAction::AddCharacter { character: ch });
                }
            });
            if ui.button("Load Demo: Jungle Dhaba").clicked() {
                self.request_project_action(
                    ui.ctx(),
                    super::PendingProjectAction::LoadDemoJungleDhaba,
                );
            }

            ui.add_space(8.0);
            ui.separator();
            ui.strong("Props");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("new_prop_kind")
                    .width(96.0)
                    .selected_text(self.new_prop_kind.label())
                    .show_ui(ui, |ui| {
                        for &k in PropKind::ALL {
                            ui.selectable_value(&mut self.new_prop_kind, k, k.label());
                        }
                    });
                if ui.small_button("+ Add").clicked() {
                    let id = self.scene.next_prop_id();
                    let color = match self.new_prop_kind {
                        PropKind::Tree | PropKind::Bush => ColorRgba::rgb(72, 168, 76),
                        PropKind::House => ColorRgba::rgb(206, 78, 66),
                        PropKind::Hut => ColorRgba::rgb(214, 174, 102),
                        PropKind::Chulha => ColorRgba::rgb(142, 92, 58),
                        PropKind::ClayPot => ColorRgba::rgb(172, 86, 46),
                        PropKind::Signboard => ColorRgba::rgb(186, 134, 78),
                        PropKind::Balloon => ColorRgba::rgb(242, 88, 128),
                        PropKind::Bench => ColorRgba::rgb(148, 98, 56),
                        PropKind::LampPost => ColorRgba::rgb(255, 232, 140),
                    };
                    let prop = Prop {
                        id,
                        name: format!("{} {}", self.new_prop_kind.label(), id),
                        kind: self.new_prop_kind,
                        position: Vec2f::new(-180.0 + (id as f32 % 4.0) * 110.0, 183.0),
                        scale: 1.0,
                        color,
                        behind: true,
                    };
                    self.scene.props.push(prop.clone());
                    self.push_history(EditAction::AddProp { prop });
                }
            });

            let mut remove_prop: Option<u32> = None;
            let mut prop_edited = false;
            for prop in &mut self.scene.props {
                ui.collapsing(format!("{} (#{})", prop.name, prop.id), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("X");
                        prop_edited |= ui
                            .add(egui::DragValue::new(&mut prop.position.x).speed(2.0))
                            .changed();
                        ui.label("Y");
                        prop_edited |= ui
                            .add(egui::DragValue::new(&mut prop.position.y).speed(2.0))
                            .changed();
                    });
                    prop_edited |= ui
                        .add(egui::Slider::new(&mut prop.scale, 0.3..=2.2).text("Scale"))
                        .changed();
                    prop_edited |= ui.checkbox(&mut prop.behind, "Behind Characters").changed();
                    if ui.small_button("Remove Prop").clicked() {
                        remove_prop = Some(prop.id);
                    }
                });
            }
            if prop_edited {
                self.mark_direct_dirty();
            }
            if let Some(pid) = remove_prop {
                if let Some(idx) = self.scene.props.iter().position(|p| p.id == pid) {
                    let prop = self.scene.props.remove(idx);
                    self.push_history(EditAction::DeleteProp { index: idx, prop });
                }
            }

            ui.add_space(8.0);
            ui.separator();
            ui.strong("Export Camera");
            let mut cam_edited = false;
            ui.horizontal(|ui| {
                ui.label("X");
                cam_edited |= ui
                    .add(egui::DragValue::new(&mut self.scene.camera.position.x).speed(2.0))
                    .changed();
                ui.label("Y");
                cam_edited |= ui
                    .add(egui::DragValue::new(&mut self.scene.camera.position.y).speed(2.0))
                    .changed();
            });
            cam_edited |= ui
                .add(egui::Slider::new(&mut self.scene.camera.zoom, 0.5..=2.2).text("Zoom"))
                .changed();
            if cam_edited {
                self.mark_direct_dirty();
            }
        });
    }

    fn left_rig_tab(&mut self, ui: &mut egui::Ui) {
        let active_id = self.active_char_id;
        ui.strong("Custom Bone Armature");
        ui.add(egui::TextEdit::singleline(&mut self.new_bone_name).hint_text("Bone name"));
        ui.horizontal(|ui| {
            let mut rig_edited = false;
            if ui.small_button("+ Child Bone").clicked() {
                if let Some(ch) = self.scene.character_mut(active_id) {
                    let parent = self.selected_bone;
                    let name = if self.new_bone_name.trim().is_empty() {
                        "Bone".to_string()
                    } else {
                        self.new_bone_name.trim().to_string()
                    };
                    let new_id = ch.add_custom_bone(&name, parent, 48.0);
                    self.selected_bone = Some(new_id);
                    self.right_tab = RightTab::Bone;
                    rig_edited = true;
                }
            }
            if ui.small_button("+ Root Bone").clicked() {
                if let Some(ch) = self.scene.character_mut(active_id) {
                    let new_id = ch.add_custom_bone("Root Bone", None, 55.0);
                    self.selected_bone = Some(new_id);
                    self.right_tab = RightTab::Bone;
                    rig_edited = true;
                }
            }
            if rig_edited {
                self.mark_direct_dirty();
            }
            if ui.small_button("Delete").clicked() {
                if let Some(bid) = self.selected_bone {
                    let before_meshes: Vec<(u32, Option<SpriteMesh>)> = self
                        .scene
                        .sprites
                        .iter()
                        .filter_map(|sp| {
                            sp.mesh
                                .as_ref()
                                .filter(|m| m.bind_character_id == active_id)
                                .map(|_| (sp.id, sp.mesh.clone()))
                        })
                        .collect();
                    let mut undo_act = None;
                    if let Some(ch) = self.scene.character_mut(active_id) {
                        if let Some(bone_snap) = ch.bone(bid).cloned() {
                            let reparented_children: Vec<u32> = ch
                                .bones
                                .iter()
                                .filter(|b| b.parent == Some(bid))
                                .map(|b| b.id)
                                .collect();
                            let removed_ik_chains = ch
                                .ik_chains
                                .iter()
                                .filter(|c| c.upper_id == bid || c.lower_id == bid)
                                .cloned()
                                .collect();
                            if ch.delete_bone(bid) {
                                self.selected_bone = ch.bones.first().map(|b| b.id);
                                self.active_ik_drag = None;
                                undo_act = Some(EditAction::DeleteBone {
                                    char_id: active_id,
                                    bone: bone_snap,
                                    reparented_children,
                                    removed_ik_chains,
                                    before_meshes,
                                });
                            }
                        }
                    }
                    if let Some(act) = undo_act {
                        self.scene.sanitize_meshes_after_bone_delete(active_id, bid);
                        self.push_history(act);
                    }
                }
            }
        });
        ui.separator();

        if let Some(ch) = self.scene.character(active_id) {
            ui.label(egui::RichText::new(format!("{} ({} bones)", ch.name, ch.bones.len())).weak());
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.show_detail_bones, "All 206");
                ui.add(
                    egui::TextEdit::singleline(&mut self.bone_filter)
                        .desired_width(125.0)
                        .hint_text("Filter bones..."),
                );
            });
            let needle = self.bone_filter.trim().to_ascii_lowercase();
            let filtering = !needle.is_empty();
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    for (bone_id, depth) in ch.hierarchy_order() {
                        if !self.show_detail_bones
                            && !filtering
                            && crate::skeleton206::is_detail_bone(bone_id)
                        {
                            continue;
                        }
                        if let Some(bone) = ch.bone(bone_id) {
                            if filtering && !bone.name.to_ascii_lowercase().contains(&needle) {
                                continue;
                            }
                            let indent = if filtering {
                                String::new()
                            } else {
                                "  ".repeat(depth.min(6))
                            };
                            let selected = self.selected_bone == Some(bone_id);
                            let label = format!(
                                "{}{} {}",
                                indent,
                                if depth == 0 { "●" } else { "└" },
                                bone.name
                            );
                            if ui.selectable_label(selected, label).clicked() {
                                self.selected_bone = Some(bone_id);
                                self.right_tab = RightTab::Bone;
                            }
                        }
                    }
                });
        }

        ui.add_space(8.0);
        ui.separator();
        ui.strong("Two-Bone IK Chains");
        let selected_lower = self.selected_bone;
        let mut ik_edited = false;
        if let Some(ch) = self.scene.character_mut(active_id) {
            if let Some(lower_id) = selected_lower {
                if let Some(parent_id) = ch.bone(lower_id).and_then(|b| b.parent) {
                    let cname = format!(
                        "{} IK",
                        ch.bone(lower_id)
                            .map(|b| b.name.as_str())
                            .unwrap_or("Chain")
                    );
                    ui.horizontal(|ui| {
                        if ui.small_button("+ Add IK (CCW)").clicked()
                            && ch.add_ik_chain(&cname, parent_id, lower_id, 1.0)
                        {
                            ik_edited = true;
                            self.status_msg = Some((format!("Added IK: {cname}"), false));
                        }
                        if ui.small_button("+ Add IK (CW)").clicked()
                            && ch.add_ik_chain(&cname, parent_id, lower_id, -1.0)
                        {
                            ik_edited = true;
                            self.status_msg = Some((format!("Added IK: {cname}"), false));
                        }
                    });
                } else {
                    ui.label(
                        egui::RichText::new("Select a child bone to create an IK chain.")
                            .small()
                            .weak(),
                    );
                }
            }

            let mut remove_idx: Option<usize> = None;
            for (idx, chain) in ch.ik_chains.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let dir_label = if chain.bend_sign >= 0.0 { "CCW" } else { "CW" };
                    ui.label(format!(
                        "{} ({}→{})",
                        chain.name, chain.upper_id, chain.lower_id
                    ));
                    if ui.small_button(dir_label).clicked() {
                        chain.bend_sign = -chain.bend_sign;
                        ik_edited = true;
                    }
                    if ui.small_button("✕").clicked() {
                        remove_idx = Some(idx);
                    }
                });
            }
            if let Some(idx) = remove_idx {
                ch.remove_ik_chain(idx);
                ik_edited = true;
                if self.active_ik_drag == Some(idx) {
                    self.active_ik_drag = None;
                }
            }
        }
        if ik_edited {
            self.mark_direct_dirty();
        }
    }

    pub(super) fn right_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("right_panel")
            .default_width(278.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.right_tab, RightTab::Bone, "Bone");
                    ui.selectable_value(&mut self.right_tab, RightTab::Sprite, "Sprite");
                    ui.selectable_value(&mut self.right_tab, RightTab::Character, "Char");
                    ui.selectable_value(&mut self.right_tab, RightTab::LipSync, "Lip");
                });
                ui.separator();

                match self.right_tab {
                    RightTab::Bone => self.right_bone_tab(ui),
                    RightTab::Sprite => self.right_sprite_tab(ui),
                    RightTab::Character => self.right_character_tab(ui),
                    RightTab::LipSync => self.right_lipsync_tab(ui),
                }
            });
    }

    fn right_bone_tab(&mut self, ui: &mut egui::Ui) {
        let Some(bone_id) = self.selected_bone else {
            ui.label("Select a bone in Rig panel or click on canvas.");
            return;
        };

        let active_id = self.active_char_id;
        let mut pose_action: Option<EditAction> = None;
        let mut bone_edited = false;
        let Some(ch) = self.scene.character_mut(active_id) else {
            return;
        };
        let Some(bone) = ch.bone_mut(bone_id) else {
            ui.label("Bone not found.");
            return;
        };

        ui.label("Rename:");
        bone_edited |= ui.text_edit_singleline(&mut bone.name).changed();
        ui.label(egui::RichText::new(format!("Bone ID: {}", bone.id)).weak());
        ui.add_space(6.0);

        let before_rot = bone.local.rotation;
        let before_pos = bone.local.position;
        let min_deg = bone.min_rotation.to_degrees();
        let max_deg = bone.max_rotation.to_degrees();
        let mut deg = bone.local.rotation.to_degrees().clamp(min_deg, max_deg);
        ui.label("Local Rotation (limited)");
        if ui
            .add(egui::Slider::new(&mut deg, min_deg..=max_deg).suffix("°"))
            .changed()
        {
            bone.set_rotation_clamped(deg.to_radians());
            pose_action = Some(EditAction::BonePose {
                char_id: active_id,
                bone_id,
                before_rot,
                after_rot: bone.local.rotation,
                before_pos,
                after_pos: bone.local.position,
            });
        }

        ui.horizontal(|ui| {
            let mut mn = min_deg;
            let mut mx = max_deg;
            ui.label("Min");
            if ui
                .add(egui::DragValue::new(&mut mn).speed(1.0).suffix("°"))
                .changed()
            {
                bone.min_rotation = mn.min(mx - 1.0).to_radians();
                bone_edited = true;
            }
            ui.label("Max");
            if ui
                .add(egui::DragValue::new(&mut mx).speed(1.0).suffix("°"))
                .changed()
            {
                bone.max_rotation = mx.max(mn + 1.0).to_radians();
                bone_edited = true;
            }
        });

        ui.add_space(6.0);
        bone_edited |= ui
            .checkbox(&mut bone.pin_position, "Pin to Parent Socket")
            .changed();
        if bone.pin_position {
            bone.local.position = bone.rest_position;
        } else {
            ui.horizontal(|ui| {
                ui.label("X");
                if ui
                    .add(egui::DragValue::new(&mut bone.local.position.x).speed(1.0))
                    .changed()
                {
                    bone.rest_position.x = bone.local.position.x;
                    bone_edited = true;
                }
                ui.label("Y");
                if ui
                    .add(egui::DragValue::new(&mut bone.local.position.y).speed(1.0))
                    .changed()
                {
                    bone.rest_position.y = bone.local.position.y;
                    bone_edited = true;
                }
            });
        }

        ui.add_space(6.0);
        bone_edited |= ui
            .add(egui::Slider::new(&mut bone.length, 10.0..=220.0).text("Length"))
            .changed();
        if ui.button("Reset This Bone").clicked() {
            bone.local.position = bone.rest_position;
            bone.set_rotation_clamped(bone.rest_rotation);
            pose_action = Some(EditAction::BonePose {
                char_id: active_id,
                bone_id,
                before_rot,
                after_rot: bone.local.rotation,
                before_pos,
                after_pos: bone.local.position,
            });
        }

        if bone_edited {
            self.mark_direct_dirty();
        }
        if let Some(act) = pose_action {
            self.push_history(act);
            if self.auto_key {
                self.record_keyframe_now();
            }
        }
    }

    fn right_sprite_tab(&mut self, ui: &mut egui::Ui) {
        let Some(sprite_id) = self.selected_sprite else {
            ui.label("Import a PNG/JPG sprite in Layers tab and select it here.");
            return;
        };
        let active_id = self.active_char_id;
        let bone_options: Vec<(u32, String)> = self
            .scene
            .character(active_id)
            .map(|c| c.bones.iter().map(|b| (b.id, b.name.clone())).collect())
            .unwrap_or_default();

        let mut moved_action: Option<EditAction> = None;
        let mut mesh_action: Option<EditAction> = None;
        let mut sprite_edited = false;
        let mut pending_status: Option<(String, bool)> = None;
        let mut trigger_auto_bind = false;
        let mut trigger_remove_mesh = false;
        let mut preset_selected_children = false;
        let mut preset_all_bones = false;
        let mut preset_ik_chain = false;

        let Some(sp) = self.scene.sprites.iter_mut().find(|s| s.id == sprite_id) else {
            ui.label("Sprite not found.");
            return;
        };

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label("Name:");
            sprite_edited |= ui.text_edit_singleline(&mut sp.name).changed();
            ui.label("File Path:");
            let path_resp = ui.text_edit_singleline(&mut sp.path);
            sprite_edited |= path_resp.changed();
            if path_resp.lost_focus() {
                self.tex_cache.invalidate(&sp.path);
            }

            ui.add_space(6.0);
            ui.label("Attached Bone:");
            let curr_label = sp
                .bone_id
                .and_then(|id| bone_options.iter().find(|(bid, _)| *bid == id))
                .map(|(_, n)| n.as_str())
                .unwrap_or("Free (World Layer)");
            egui::ComboBox::from_id_salt("sprite_bone_attach")
                .selected_text(curr_label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(sp.bone_id.is_none(), "Free (World Layer)")
                        .clicked()
                        && (sp.bone_id.is_some() || sp.character_id.is_some())
                    {
                        sp.bone_id = None;
                        sp.character_id = None;
                        sprite_edited = true;
                    }
                    for (bid, bname) in &bone_options {
                        if ui
                            .selectable_label(sp.bone_id == Some(*bid), bname)
                            .clicked()
                            && (sp.bone_id != Some(*bid) || sp.character_id != Some(active_id))
                        {
                            sp.bone_id = Some(*bid);
                            sp.character_id = Some(active_id);
                            sprite_edited = true;
                        }
                    }
                });

            let before_offset = sp.offset;
            ui.add_space(6.0);
            let mut moved = false;
            ui.horizontal(|ui| {
                ui.label("Offset X");
                moved |= ui
                    .add(egui::DragValue::new(&mut sp.offset.x).speed(1.5))
                    .changed();
                ui.label("Y");
                moved |= ui
                    .add(egui::DragValue::new(&mut sp.offset.y).speed(1.5))
                    .changed();
            });
            let after_offset = sp.offset;
            let mut deg = sp.rotation.to_degrees();
            if ui
                .add(egui::Slider::new(&mut deg, -180.0..=180.0).text("Rotation°"))
                .changed()
            {
                sp.rotation = deg.to_radians();
                sprite_edited = true;
            }
            sprite_edited |= ui
                .add(egui::Slider::new(&mut sp.scale, 0.05..=3.0).text("Scale"))
                .changed();
            sprite_edited |= ui
                .add(egui::Slider::new(&mut sp.opacity, 0.0..=1.0).text("Opacity"))
                .changed();
            sprite_edited |= ui
                .add(egui::DragValue::new(&mut sp.z_order).prefix("Layer Z: "))
                .changed();
            ui.horizontal(|ui| {
                sprite_edited |= ui.checkbox(&mut sp.flip_x, "Flip X").changed();
                sprite_edited |= ui.checkbox(&mut sp.visible, "Visible").changed();
            });

            if moved {
                moved_action = Some(EditAction::MoveSprite {
                    sprite_id,
                    before_offset,
                    after_offset,
                });
            }

            // 2D Mesh Deformation (Skinning) section
            ui.add_space(8.0);
            ui.separator();
            ui.strong("2D Mesh Deformation (Skinning)");
            if let Some(ref m) = sp.mesh {
                ui.label(
                    egui::RichText::new(format!(
                        "Active: {}×{} ({} verts, {} tris, {} bones)",
                        m.cols,
                        m.rows,
                        m.vertices.len(),
                        m.indices.len(),
                        m.bind_bone_transforms.len()
                    ))
                    .small()
                    .color(egui::Color32::from_rgb(80, 210, 235)),
                );
            } else {
                ui.label(egui::RichText::new("Mode: Rigid Quad").small().weak());
            }

            ui.add(egui::Slider::new(&mut self.mesh_cols, 2..=20).text("Cols"));
            ui.add(egui::Slider::new(&mut self.mesh_rows, 2..=20).text("Rows"));
            ui.add(
                egui::Slider::new(&mut self.mesh_falloff, 5.0..=150.0).text("Smoothness / Falloff"),
            );

            ui.add_space(4.0);
            ui.label("Bind Bones Presets:");
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Selected + Children").clicked() {
                    preset_selected_children = true;
                }
                if ui.small_button("All Bones").clicked() {
                    preset_all_bones = true;
                }
                if ui.small_button("Active IK Chain").clicked() {
                    preset_ik_chain = true;
                }
            });

            if !bone_options.is_empty() {
                ui.collapsing(
                    format!("Bone Selection ({} selected)", self.mesh_bind_bones.len()),
                    |ui| {
                        for (bid, bname) in &bone_options {
                            let mut checked = self.mesh_bind_bones.contains(bid);
                            if ui
                                .checkbox(&mut checked, format!("{bname} (#{bid})"))
                                .changed()
                            {
                                if checked {
                                    self.mesh_bind_bones.insert(*bid);
                                } else {
                                    self.mesh_bind_bones.remove(bid);
                                }
                            }
                        }
                    },
                );
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Auto-Bind Mesh").clicked() {
                    trigger_auto_bind = true;
                }
                if ui
                    .add_enabled(
                        sp.mesh.is_some(),
                        egui::Button::new("Remove Mesh (Rigid Quad)"),
                    )
                    .clicked()
                {
                    trigger_remove_mesh = true;
                }
            });
            ui.checkbox(&mut self.show_mesh_wireframe, "Show Mesh Wireframe");
        });

        // Apply quick bone selection presets after releasing mutable borrow on `self.scene.sprites`
        if preset_selected_children {
            if let (Some(ch), Some(root_bid)) =
                (self.scene.character(active_id), self.selected_bone)
            {
                self.mesh_bind_bones.clear();
                let mut stack = vec![root_bid];
                while let Some(bid) = stack.pop() {
                    if self.mesh_bind_bones.insert(bid) {
                        for b in &ch.bones {
                            if b.parent == Some(bid) {
                                stack.push(b.id);
                            }
                        }
                    }
                }
                pending_status = Some((
                    format!(
                        "Selected {} bone(s) for mesh binding.",
                        self.mesh_bind_bones.len()
                    ),
                    false,
                ));
            } else {
                pending_status = Some(("Select a bone first.".into(), true));
            }
        }
        if preset_all_bones {
            if let Some(ch) = self.scene.character(active_id) {
                self.mesh_bind_bones = ch.bones.iter().map(|b| b.id).collect();
                pending_status = Some((
                    format!(
                        "Selected all {} character bones.",
                        self.mesh_bind_bones.len()
                    ),
                    false,
                ));
            }
        }
        if preset_ik_chain {
            if let Some(ch) = self.scene.character(active_id) {
                let chain = self
                    .selected_bone
                    .and_then(|bid| {
                        ch.ik_chains
                            .iter()
                            .find(|c| c.upper_id == bid || c.lower_id == bid)
                    })
                    .or_else(|| ch.ik_chains.first());
                if let Some(c) = chain {
                    self.mesh_bind_bones.clear();
                    self.mesh_bind_bones.insert(c.upper_id);
                    self.mesh_bind_bones.insert(c.lower_id);
                    pending_status =
                        Some((format!("Selected IK chain '{}' bones.", c.name), false));
                } else {
                    pending_status = Some(("Character has no IK chains.".into(), true));
                }
            }
        }

        if trigger_auto_bind {
            let sprite_snap = self
                .scene
                .sprites
                .iter()
                .find(|s| s.id == sprite_id)
                .cloned();
            let ch_snap = self.scene.character(active_id).cloned();
            match (sprite_snap, ch_snap) {
                (Some(sp_snap), Some(ch)) => {
                    let size_opt = self.tex_cache.size_of(&sp_snap.path).or_else(|| {
                        load_rgba_image(std::path::Path::new(sp_snap.path.trim()))
                            .ok()
                            .map(|img| (img.width() as f32, img.height() as f32))
                    });
                    if let Some(sprite_size) = size_opt {
                        let valid_ids: std::collections::BTreeSet<u32> =
                            ch.bones.iter().map(|b| b.id).collect();
                        let mut bind_ids: Vec<u32> = self
                            .mesh_bind_bones
                            .iter()
                            .copied()
                            .filter(|id| valid_ids.contains(id))
                            .collect();
                        if bind_ids.is_empty() {
                            bind_ids = ch.bones.iter().map(|b| b.id).collect();
                        }
                        let mut new_mesh =
                            SpriteMesh::generate_grid(self.mesh_cols, self.mesh_rows);
                        auto_bind_weights(
                            &mut new_mesh,
                            &sp_snap,
                            sprite_size,
                            &ch,
                            &bind_ids,
                            self.mesh_falloff,
                        );
                        let msg = format!(
                            "Bound {}×{} mesh ({} verts, {} tris) to {} bone(s).",
                            new_mesh.cols,
                            new_mesh.rows,
                            new_mesh.vertices.len(),
                            new_mesh.indices.len(),
                            new_mesh.bind_bone_transforms.len()
                        );
                        if let Some(sp_mut) =
                            self.scene.sprites.iter_mut().find(|s| s.id == sprite_id)
                        {
                            let before = sp_mut.mesh.clone();
                            sp_mut.mesh = Some(new_mesh.clone());
                            mesh_action = Some(EditAction::SetSpriteMesh {
                                sprite_id,
                                before,
                                after: Some(new_mesh),
                            });
                        }
                        pending_status = Some((msg, false));
                    } else {
                        pending_status = Some((
                            format!("Could not load sprite image dimensions: {}", sp_snap.path),
                            true,
                        ));
                    }
                }
                _ => {
                    pending_status =
                        Some(("Select a valid character and sprite first.".into(), true));
                }
            }
        }

        if trigger_remove_mesh {
            if let Some(sp_mut) = self.scene.sprites.iter_mut().find(|s| s.id == sprite_id) {
                if let Some(before) = sp_mut.mesh.take() {
                    mesh_action = Some(EditAction::SetSpriteMesh {
                        sprite_id,
                        before: Some(before),
                        after: None,
                    });
                    pending_status = Some(("Reverted sprite to rigid quad.".into(), false));
                }
            }
        }

        if sprite_edited {
            self.mark_direct_dirty();
        }
        if let Some(act) = moved_action {
            self.push_history(act);
        }
        if let Some(act) = mesh_action {
            self.push_history(act);
        }
        if let Some(st) = pending_status {
            self.status_msg = Some(st);
        }
    }

    fn right_character_tab(&mut self, ui: &mut egui::Ui) {
        let active_id = self.active_char_id;
        let mut root_action: Option<EditAction> = None;
        let mut face_changed = false;
        let mut char_edited = false;
        let Some(ch) = self.scene.character_mut(active_id) else {
            return;
        };

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label("Name:");
            char_edited |= ui.text_edit_singleline(&mut ch.name).changed();

            let before_pos = ch.root_position;
            let before_rest = ch.rest_root_position;
            let mut moved = false;
            ui.horizontal(|ui| {
                ui.label("X");
                if ui
                    .add(egui::DragValue::new(&mut ch.root_position.x).speed(2.0))
                    .changed()
                {
                    ch.rest_root_position.x = ch.root_position.x;
                    moved = true;
                }
                ui.label("Y");
                if ui
                    .add(egui::DragValue::new(&mut ch.root_position.y).speed(2.0))
                    .changed()
                {
                    ch.rest_root_position.y = ch.root_position.y;
                    moved = true;
                }
            });
            if moved {
                root_action = Some(EditAction::CharacterRoot {
                    char_id: active_id,
                    before_pos,
                    after_pos: ch.root_position,
                    before_rest,
                    after_rest: ch.rest_root_position,
                });
            }

            char_edited |= ui
                .add(egui::Slider::new(&mut ch.scale, 0.4..=2.0).text("Scale"))
                .changed();
            char_edited |= ui.checkbox(&mut ch.flip_x, "Flip Horizontal").changed();

            ui.separator();
            ui.strong("Expression & Outfit");
            egui::ComboBox::from_id_salt("expr_style_sel")
                .selected_text(ch.expression.label())
                .show_ui(ui, |ui| {
                    for &ex in Expression::ALL {
                        char_edited |= ui
                            .selectable_value(&mut ch.expression, ex, ex.label())
                            .changed();
                    }
                });
            egui::ComboBox::from_id_salt("outfit_style_sel")
                .selected_text(ch.outfit.label())
                .show_ui(ui, |ui| {
                    for &o in OutfitKind::ALL {
                        char_edited |= ui.selectable_value(&mut ch.outfit, o, o.label()).changed();
                    }
                });
            egui::ComboBox::from_id_salt("hair_style_sel")
                .selected_text(ch.hair_style.label())
                .show_ui(ui, |ui| {
                    for &h in HairStyle::ALL {
                        char_edited |= ui
                            .selectable_value(&mut ch.hair_style, h, h.label())
                            .changed();
                    }
                });
            ui.horizontal(|ui| {
                char_edited |= ui.checkbox(&mut ch.has_mustache, "Mustache").changed();
                char_edited |= ui.checkbox(&mut ch.has_beard, "Beard").changed();
                char_edited |= ui.checkbox(&mut ch.has_bindi, "Bindi").changed();
            });
            ui.horizontal(|ui| {
                ui.label("Mouth:");
                egui::ComboBox::from_id_salt("mouth_selector")
                    .selected_text(ch.mouth_shape.label())
                    .show_ui(ui, |ui| {
                        for &shape in MouthShape::ALL {
                            if ui
                                .selectable_value(&mut ch.mouth_shape, shape, shape.label())
                                .changed()
                            {
                                face_changed = true;
                                char_edited = true;
                            }
                        }
                    });
                if ui.checkbox(&mut ch.blinking, "Blink").changed() {
                    face_changed = true;
                    char_edited = true;
                }
            });

            let mut hc = [ch.hair_color.r, ch.hair_color.g, ch.hair_color.b];
            ui.horizontal(|ui| {
                ui.label("Hair Color:");
                if ui.color_edit_button_srgb(&mut hc).changed() {
                    ch.hair_color = ColorRgba::rgb(hc[0], hc[1], hc[2]);
                    char_edited = true;
                }
            });
            for (label, part) in [
                ("Skin:", "skin"),
                ("Shirt:", "shirt"),
                ("Pants:", "pants"),
                ("Shoe:", "shoe"),
            ] {
                let c = ch.sample_color(part);
                let mut rgb = [c.r, c.g, c.b];
                ui.horizontal(|ui| {
                    ui.label(label);
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        ch.recolor(part, ColorRgba::rgb(rgb[0], rgb[1], rgb[2]));
                        char_edited = true;
                    }
                });
            }

            ui.separator();
            char_edited |= ui
                .checkbox(&mut ch.show_bubble, "Show Speech Bubble")
                .changed();
            char_edited |= ui
                .add(egui::TextEdit::multiline(&mut ch.speech_text).desired_rows(2))
                .changed();
        });

        if char_edited {
            self.mark_direct_dirty();
        }
        if let Some(act) = root_action {
            self.push_history(act);
        }
        if face_changed && self.auto_key {
            self.record_keyframe_now();
        }
    }

    fn right_lipsync_tab(&mut self, ui: &mut egui::Ui) {
        ui.strong("Automatic Lip-Sync");
        ui.label("1. Text-to-Lip-Sync (Hindi / English)");
        ui.add(egui::TextEdit::multiline(&mut self.dialogue_input).desired_rows(3));
        if ui.button("Generate From Text").clicked() {
            let events = generate_text_lipsync(&self.dialogue_input, 0.0, self.duration);
            let count = events.len();
            self.active_clip_mut().mouth_events = events;
            let active_id = self.active_char_id;
            if let Some(ch) = self.scene.character_mut(active_id) {
                ch.speech_text = self.dialogue_input.clone();
                ch.show_bubble = true;
            }
            self.mark_direct_dirty();
            self.status_msg = Some((format!("Generated {} lip-sync visemes!", count), false));
        }

        ui.add_space(10.0);
        ui.separator();
        ui.label("2. WAV Audio Auto Lip-Sync");
        ui.add(egui::TextEdit::singleline(&mut self.wav_path_input).hint_text("C:\\voice.wav"));
        if ui.button("Analyze WAV & Sync").clicked() {
            let p = PathBuf::from(self.wav_path_input.trim());
            match analyze_wav_lipsync(&p, self.fps) {
                Ok((events, dur)) => {
                    let count = events.len();
                    let audio_path = self.wav_path_input.trim().to_string();
                    let clip = self.active_clip_mut();
                    clip.mouth_events = events;
                    clip.audio_path = Some(audio_path);
                    self.duration = self.duration.max(dur.max(0.5));
                    self.sync_clip_durations();
                    self.current_time = 0.0;
                    self.mark_direct_dirty();
                    self.status_msg = Some((
                        format!("Synced {} visemes ({:.2}s WAV)!", count, dur),
                        false,
                    ));
                }
                Err(e) => self.status_msg = Some((e, true)),
            }
        }
        ui.add_space(8.0);
        let ev_count = self
            .active_clip()
            .map(|c| c.mouth_events.len())
            .unwrap_or(0);
        ui.label(format!("Viseme Events: {ev_count}"));
        if ui.button("Clear Lip-Sync").clicked() {
            let mut cleared = false;
            if let Some(c) = self.clips.get_mut(&self.active_char_id) {
                if !c.mouth_events.is_empty() || c.audio_path.is_some() {
                    c.mouth_events.clear();
                    c.audio_path = None;
                    cleared = true;
                }
            }
            if cleared {
                self.mark_direct_dirty();
            }
        }
    }
}
