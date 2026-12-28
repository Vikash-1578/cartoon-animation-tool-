use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

use crate::anim::{
    demo_jump_clip, demo_talk_clip, demo_walk_clip, demo_wave_clip, AnimationClip, Easing, Keyframe,
};
use crate::export::{export_mp4, ExportConfig};
use crate::lipsync::{analyze_wav_lipsync, generate_text_lipsync};
use crate::model::{
    demo_scene, preset_chintu, preset_dada, preset_meera, preset_raju, preset_ramesh, preset_sita,
    ColorRgba, Expression, HairStyle, MouthShape, OutfitKind, PlaceKind, Prop, PropKind, Scene,
    Vec2f,
};
use crate::project::{load_project, save_project, ProjectFile};
use crate::renderer::{draw_scene, hit_test_bone, hit_test_ik_handle, ViewTransform};
use crate::rig::{solve_fk, solve_two_bone_ik, DEFAULT_IK_CHAINS};
use crate::story::demo_jungle_dhaba_story;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeftTab {
    Scene,
    Rig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightTab {
    Bone,
    Character,
    LipSync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportPreset {
    Hd720p,
    FullHd1080p,
    VerticalShorts,
}

impl ExportPreset {
    fn dims(self) -> (u32, u32) {
        match self {
            ExportPreset::Hd720p => (1280, 720),
            ExportPreset::FullHd1080p => (1920, 1080),
            ExportPreset::VerticalShorts => (720, 1280),
        }
    }

    fn label(self) -> &'static str {
        match self {
            ExportPreset::Hd720p => "720p (16:9)",
            ExportPreset::FullHd1080p => "1080p (16:9)",
            ExportPreset::VerticalShorts => "Shorts (9:16)",
        }
    }
}

pub struct CartoonApp {
    scene: Scene,
    active_char_id: u32,
    left_tab: LeftTab,
    right_tab: RightTab,
    show_bones: bool,
    show_ik: bool,
    selected_bone: Option<u32>,
    active_ik_drag: Option<usize>,
    active_bone_drag: Option<u32>,
    hovered_ik: Option<usize>,
    pan: Vec2,
    zoom: f32,

    // Timeline
    clip: AnimationClip,
    current_time: f32,
    playing: bool,
    looping: bool,
    auto_key: bool,
    selected_easing: Easing,
    last_tick: Option<Instant>,

    // Save / Load & Export
    project_path: String,
    export_path: String,
    export_preset: ExportPreset,
    export_status: Arc<Mutex<Option<(String, bool)>>>,
    exporting: Arc<Mutex<bool>>,

    // Lip-Sync inputs
    wav_path_input: String,
    dialogue_input: String,

    // Add Prop defaults
    new_prop_kind: PropKind,

    status_msg: Option<(String, bool)>,
}

impl Default for CartoonApp {
    fn default() -> Self {
        Self {
            scene: demo_scene(),
            active_char_id: 1,
            left_tab: LeftTab::Rig,
            right_tab: RightTab::Bone,
            show_bones: true,
            show_ik: true,
            selected_bone: Some(7),
            active_ik_drag: None,
            active_bone_drag: None,
            hovered_ik: None,
            pan: Vec2::ZERO,
            zoom: 1.0,
            clip: AnimationClip::new("Animation 1", 3.0),
            current_time: 0.0,
            playing: false,
            looping: true,
            auto_key: false,
            selected_easing: Easing::Smooth,
            last_tick: None,
            project_path: "chintu_scene.cartoon.json".into(),
            export_path: "cartoon_export.mp4".into(),
            export_preset: ExportPreset::Hd720p,
            export_status: Arc::new(Mutex::new(None)),
            exporting: Arc::new(Mutex::new(false)),
            wav_path_input: String::new(),
            dialogue_input: "Namaste dosto! Aaj hum cartoon banate hain!".into(),
            new_prop_kind: PropKind::House,
            status_msg: None,
        }
    }
}

impl eframe::App for CartoonApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_export_status(ctx);
        self.advance_playback(ctx);

        self.top_bar(ctx);
        self.left_panel(ctx);
        self.right_panel(ctx);
        self.bottom_timeline(ctx);
        self.center_viewport(ctx);
    }
}

impl CartoonApp {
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
        if self.current_time >= self.clip.duration {
            if self.looping {
                self.current_time %= self.clip.duration;
            } else {
                self.current_time = self.clip.duration;
                self.playing = false;
            }
        }

        let active_id = self.active_char_id;
        if let Some(ch) = self.scene.character_mut(active_id) {
            self.clip.sample_into(self.current_time, ch);
        }

        ctx.request_repaint();
    }

    fn record_keyframe_now(&mut self) {
        let active_id = self.active_char_id;
        if let Some(ch) = self.scene.character(active_id) {
            let kf = Keyframe::capture(ch, self.current_time, self.selected_easing);
            self.clip.upsert_keyframe(kf);
        }
    }

    fn start_export_mp4(&mut self) {
        if let Ok(mut busy) = self.exporting.lock() {
            if *busy {
                return;
            }
            *busy = true;
        }

        let (w, h) = self.export_preset.dims();
        let fps = self.clip.fps.clamp(12.0, 60.0) as u32;
        let out = PathBuf::from(self.export_path.trim());
        let scene = self.scene.clone();
        let clip = self.clip.clone();
        let status = Arc::clone(&self.export_status);
        let exporting = Arc::clone(&self.exporting);

        self.status_msg = Some((format!("Rendering {} ({}x{})...", out.display(), w, h), false));

        thread::spawn(move || {
            let res = export_mp4(&scene, &clip, &out, &ExportConfig { width: w, height: h, fps });
            if let Ok(mut st) = status.lock() {
                *st = Some(match res {
                    Ok(frames) => (format!("Exported {} frames -> {}", frames, out.display()), false),
                    Err(e) => (format!("Export error: {e}"), true),
                });
            }
            if let Ok(mut busy) = exporting.lock() {
                *busy = false;
            }
        });
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        let is_exporting = self.exporting.lock().map(|b| *b).unwrap_or(false);

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Cartoon Maker Pro");
                ui.label(egui::RichText::new("2D Studio").weak());
                ui.separator();

                ui.checkbox(&mut self.show_bones, "Bones");
                ui.checkbox(&mut self.show_ik, "IK");

                if ui.button("Reset Pose").clicked() {
                    self.playing = false;
                    let active_id = self.active_char_id;
                    if let Some(ch) = self.scene.character_mut(active_id) {
                        ch.reset_pose();
                    }
                    self.pan = Vec2::ZERO;
                    self.zoom = 1.0;
                }

                ui.separator();
                let mut face_changed = false;
                let active_id = self.active_char_id;
                if let Some(ch) = self.scene.character_mut(active_id) {
                    ui.label("Mouth:");
                    egui::ComboBox::from_id_salt("mouth_selector")
                        .width(96.0)
                        .selected_text(ch.mouth_shape.label())
                        .show_ui(ui, |ui| {
                            for &shape in MouthShape::ALL {
                                if ui.selectable_value(&mut ch.mouth_shape, shape, shape.label()).changed() {
                                    face_changed = true;
                                }
                            }
                        });
                    if ui.checkbox(&mut ch.blinking, "Blink").changed() {
                        face_changed = true;
                    }
                }
                if face_changed && self.auto_key {
                    self.record_keyframe_now();
                }

                ui.separator();
                ui.label("Place:");
                let mut place = self.scene.place;
                egui::ComboBox::from_id_salt("place_selector")
                    .width(105.0)
                    .selected_text(place.label())
                    .show_ui(ui, |ui| {
                        for &p in PlaceKind::ALL {
                            if ui.selectable_value(&mut place, p, p.label()).changed() {
                                self.scene.apply_place(place);
                            }
                        }
                    });
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Project:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.project_path)
                        .desired_width(185.0)
                        .hint_text("scene.cartoon.json"),
                );

                if ui.button("Save JSON").clicked() {
                    let path = PathBuf::from(self.project_path.trim());
                    let project = ProjectFile::new(self.scene.clone(), self.clip.clone());
                    self.status_msg = Some(match save_project(&path, &project) {
                        Ok(()) => (format!("Saved: {}", path.display()), false),
                        Err(e) => (e, true),
                    });
                }

                if ui.button("Load JSON").clicked() {
                    let path = PathBuf::from(self.project_path.trim());
                    match load_project(&path) {
                        Ok(project) => {
                            self.playing = false;
                            self.scene = project.scene;
                            self.clip = project.clip;
                            self.current_time = self.current_time.clamp(0.0, self.clip.duration);
                            if let Some(first) = self.scene.characters.first() {
                                self.active_char_id = first.id;
                                self.selected_bone = first.bones.first().map(|b| b.id);
                            }
                            self.status_msg = Some((
                                format!("Loaded: {} ({} keys)", path.display(), self.clip.keyframes.len()),
                                false,
                            ));
                        }
                        Err(e) => self.status_msg = Some((e, true)),
                    }
                }

                ui.separator();
                ui.label("MP4:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.export_path)
                        .desired_width(150.0)
                        .hint_text("output.mp4"),
                );
                egui::ComboBox::from_id_salt("export_preset")
                    .width(96.0)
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
                    .add_enabled(!is_exporting, egui::Button::new(if is_exporting { "Rendering..." } else { "Export MP4" }))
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

    fn left_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("left_panel")
            .default_width(228.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.left_tab, LeftTab::Scene, "Scene");
                    ui.selectable_value(&mut self.left_tab, LeftTab::Rig, "Rig / Bones");
                });
                ui.separator();

                match self.left_tab {
                    LeftTab::Scene => self.left_scene_tab(ui),
                    LeftTab::Rig => self.left_rig_tab(ui),
                }
            });
    }

    fn left_scene_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong("Characters");
            let mut remove_char: Option<u32> = None;
            for ch in &self.scene.characters {
                ui.horizontal(|ui| {
                    let active = self.active_char_id == ch.id;
                    if ui.selectable_label(active, format!("👤 {}", ch.name)).clicked() {
                        self.active_char_id = ch.id;
                    }
                    if self.scene.characters.len() > 1 && ui.small_button("✕").clicked() {
                        remove_char = Some(ch.id);
                    }
                });
            }
            if let Some(id) = remove_char {
                self.scene.characters.retain(|c| c.id != id);
                if self.active_char_id == id {
                    self.active_char_id = self.scene.characters.first().map(|c| c.id).unwrap_or(1);
                }
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.small_button("+ Chintu").clicked() {
                    let id = self.scene.next_character_id();
                    let offset = (self.scene.characters.len() as f32 - 0.5) * 140.0;
                    self.scene.characters.push(preset_chintu(id, Vec2f::new(offset, 45.0)));
                    self.active_char_id = id;
                }
                if ui.small_button("+ Meera").clicked() {
                    let id = self.scene.next_character_id();
                    let offset = (self.scene.characters.len() as f32 - 0.5) * 140.0;
                    let mut m = preset_meera(id, Vec2f::new(offset, 45.0));
                    m.flip_x = true;
                    self.scene.characters.push(m);
                    self.active_char_id = id;
                }
                if ui.small_button("+ Raju").clicked() {
                    let id = self.scene.next_character_id();
                    let offset = (self.scene.characters.len() as f32 - 0.5) * 140.0;
                    self.scene.characters.push(preset_raju(id, Vec2f::new(offset, 45.0)));
                    self.active_char_id = id;
                }
            });
            ui.horizontal(|ui| {
                if ui.small_button("+ Ramesh").clicked() {
                    let id = self.scene.next_character_id();
                    self.scene.characters.push(preset_ramesh(id, Vec2f::new(-20.0, 46.0)));
                    self.active_char_id = id;
                }
                if ui.small_button("+ Sita").clicked() {
                    let id = self.scene.next_character_id();
                    let mut s = preset_sita(id, Vec2f::new(150.0, 52.0));
                    s.flip_x = true;
                    s.scale = 0.92;
                    self.scene.characters.push(s);
                    self.active_char_id = id;
                }
                if ui.small_button("+ Dada").clicked() {
                    let id = self.scene.next_character_id();
                    let mut d = preset_dada(id, Vec2f::new(260.0, 56.0));
                    d.flip_x = true;
                    d.scale = 0.88;
                    self.scene.characters.push(d);
                    self.active_char_id = id;
                }
            });
            if ui.button("Load Jungle Dhaba Scene").clicked() {
                let st = demo_jungle_dhaba_story();
                if let Some(shot) = st.shots.into_iter().next() {
                    self.playing = false;
                    self.scene = shot.scene;
                    self.active_char_id = self.scene.characters.first().map(|c| c.id).unwrap_or(1);
                    if let Some(c) = shot.character_clips.get(&self.active_char_id) {
                        self.clip = c.clone();
                    }
                    self.current_time = 0.0;
                    self.status_msg = Some(("Loaded Jungle Dhaba story scene!".into(), false));
                }
            }

            ui.add_space(10.0);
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
                    self.scene.props.push(Prop {
                        id,
                        name: format!("{} {}", self.new_prop_kind.label(), id),
                        kind: self.new_prop_kind,
                        position: Vec2f::new(-180.0 + (id as f32 % 4.0) * 110.0, 183.0),
                        scale: 1.0,
                        color,
                        behind: true,
                    });
                }
            });

            let mut remove_prop: Option<u32> = None;
            for prop in &mut self.scene.props {
                ui.collapsing(format!("{} (#{})", prop.name, prop.id), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("X");
                        ui.add(egui::DragValue::new(&mut prop.position.x).speed(2.0));
                        ui.label("Y");
                        ui.add(egui::DragValue::new(&mut prop.position.y).speed(2.0));
                    });
                    ui.add(egui::Slider::new(&mut prop.scale, 0.3..=2.2).text("Scale"));
                    ui.checkbox(&mut prop.behind, "Behind Characters");
                    if ui.small_button("Remove Prop").clicked() {
                        remove_prop = Some(prop.id);
                    }
                });
            }
            if let Some(pid) = remove_prop {
                self.scene.props.retain(|p| p.id != pid);
            }

            ui.add_space(10.0);
            ui.separator();
            ui.strong("Export Camera");
            ui.horizontal(|ui| {
                ui.label("X");
                ui.add(egui::DragValue::new(&mut self.scene.camera.position.x).speed(2.0));
                ui.label("Y");
                ui.add(egui::DragValue::new(&mut self.scene.camera.position.y).speed(2.0));
            });
            ui.add(egui::Slider::new(&mut self.scene.camera.zoom, 0.5..=2.2).text("Zoom"));
        });
    }

    fn left_rig_tab(&mut self, ui: &mut egui::Ui) {
        let active_id = self.active_char_id;
        if let Some(ch) = self.scene.character(active_id) {
            ui.strong(format!("Rig: {}", ch.name));
            ui.add_space(4.0);

            egui::ScrollArea::vertical().show(ui, |ui| {
                for (bone_id, depth) in ch.hierarchy_order() {
                    if let Some(bone) = ch.bone(bone_id) {
                        let indent = "  ".repeat(depth);
                        let selected = self.selected_bone == Some(bone_id);
                        let label = format!(
                            "{}{} {}",
                            indent,
                            if depth == 0 { "●" } else { "└" },
                            bone.name
                        );
                        if ui.selectable_label(selected, label).clicked() {
                            self.selected_bone = Some(bone_id);
                        }
                    }
                }
            });
        }
    }

    fn right_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("right_panel")
            .default_width(270.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.right_tab, RightTab::Bone, "Bone");
                    ui.selectable_value(&mut self.right_tab, RightTab::Character, "Char");
                    ui.selectable_value(&mut self.right_tab, RightTab::LipSync, "Lip-Sync");
                });
                ui.separator();

                match self.right_tab {
                    RightTab::Bone => self.right_bone_tab(ui),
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

        let mut pose_changed = false;
        let active_id = self.active_char_id;
        let Some(ch) = self.scene.character_mut(active_id) else {
            return;
        };
        let Some(bone) = ch.bone_mut(bone_id) else {
            ui.label("Bone not found.");
            return;
        };

        ui.strong(&bone.name);
        ui.label(egui::RichText::new(format!("ID: {}", bone.id)).weak());
        ui.add_space(10.0);

        let min_deg = bone.min_rotation.to_degrees();
        let max_deg = bone.max_rotation.to_degrees();
        let mut deg = bone.local.rotation.to_degrees().clamp(min_deg, max_deg);
        ui.label("Local Rotation (limited)");
        if ui
            .add(egui::Slider::new(&mut deg, min_deg..=max_deg).suffix("°"))
            .changed()
        {
            bone.set_rotation_clamped(deg.to_radians());
            pose_changed = true;
        }
        ui.label(
            egui::RichText::new(format!("Limits: {:.0}° to {:.0}°", min_deg, max_deg))
                .small()
                .weak(),
        );

        ui.add_space(8.0);
        ui.label("Local Position");
        if bone.pin_position {
            ui.label(
                egui::RichText::new(format!(
                    "Locked to parent socket ({:.0}, {:.0})",
                    bone.rest_position.x, bone.rest_position.y
                ))
                .small()
                .weak(),
            );
            bone.local.position = bone.rest_position;
        } else {
            ui.horizontal(|ui| {
                ui.label("X");
                ui.add(egui::DragValue::new(&mut bone.local.position.x).speed(1.0));
                ui.label("Y");
                ui.add(egui::DragValue::new(&mut bone.local.position.y).speed(1.0));
            });
        }

        ui.add_space(8.0);
        ui.label("Bone Length");
        ui.add(egui::Slider::new(&mut bone.length, 10.0..=150.0));

        ui.add_space(12.0);
        if ui.button("Reset This Bone").clicked() {
            bone.local.position = bone.rest_position;
            bone.set_rotation_clamped(bone.rest_rotation);
            pose_changed = true;
        }

        ui.add_space(14.0);
        ui.separator();
        ui.strong("Two-Bone IK Handles");
        ui.label(
            egui::RichText::new("Drag green rings on hands/feet to bend the entire arm or leg automatically.")
                .small()
                .weak(),
        );

        if pose_changed && self.auto_key {
            self.record_keyframe_now();
        }
    }

    fn right_character_tab(&mut self, ui: &mut egui::Ui) {
        let active_id = self.active_char_id;
        let Some(ch) = self.scene.character_mut(active_id) else {
            return;
        };

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label("Name:");
            ui.text_edit_singleline(&mut ch.name);

            ui.add_space(6.0);
            ui.label("Position (X, Y)");
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut ch.root_position.x).speed(2.0)).changed() {
                    ch.rest_root_position.x = ch.root_position.x;
                }
                if ui.add(egui::DragValue::new(&mut ch.root_position.y).speed(2.0)).changed() {
                    ch.rest_root_position.y = ch.root_position.y;
                }
            });

            ui.add_space(6.0);
            ui.add(egui::Slider::new(&mut ch.scale, 0.4..=2.0).text("Scale"));
            ui.checkbox(&mut ch.flip_x, "Flip Horizontal (Face Left/Right)");

            ui.add_space(8.0);
            ui.separator();
            ui.strong("Appearance & Story Style");
            ui.horizontal(|ui| {
                ui.label("Mood:");
                egui::ComboBox::from_id_salt("expr_style_sel")
                    .selected_text(ch.expression.label())
                    .show_ui(ui, |ui| {
                        for &ex in Expression::ALL {
                            ui.selectable_value(&mut ch.expression, ex, ex.label());
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("Outfit:");
                egui::ComboBox::from_id_salt("outfit_style_sel")
                    .selected_text(ch.outfit.label())
                    .show_ui(ui, |ui| {
                        for &o in OutfitKind::ALL {
                            ui.selectable_value(&mut ch.outfit, o, o.label());
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut ch.has_mustache, "Mustache");
                ui.checkbox(&mut ch.has_beard, "Beard");
                ui.checkbox(&mut ch.has_bindi, "Bindi");
            });
            ui.horizontal(|ui| {
                ui.label("Hair:");
                egui::ComboBox::from_id_salt("hair_style_sel")
                    .selected_text(ch.hair_style.label())
                    .show_ui(ui, |ui| {
                        for &h in HairStyle::ALL {
                            ui.selectable_value(&mut ch.hair_style, h, h.label());
                        }
                    });
            });

            let mut hc = [ch.hair_color.r, ch.hair_color.g, ch.hair_color.b];
            ui.horizontal(|ui| {
                ui.label("Hair Color:");
                if ui.color_edit_button_srgb(&mut hc).changed() {
                    ch.hair_color = ColorRgba::rgb(hc[0], hc[1], hc[2]);
                }
            });

            for (label, part) in [
                ("Skin Color:", "skin"),
                ("Shirt Color:", "shirt"),
                ("Pants Color:", "pants"),
                ("Shoe Color:", "shoe"),
            ] {
                let c = ch.sample_color(part);
                let mut rgb = [c.r, c.g, c.b];
                ui.horizontal(|ui| {
                    ui.label(label);
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        ch.recolor(part, ColorRgba::rgb(rgb[0], rgb[1], rgb[2]));
                    }
                });
            }

            ui.add_space(8.0);
            ui.separator();
            ui.strong("Speech Bubble");
            ui.checkbox(&mut ch.show_bubble, "Show Speech Bubble");
            ui.add(
                egui::TextEdit::multiline(&mut ch.speech_text)
                    .desired_rows(2)
                    .hint_text("Type cartoon dialogue..."),
            );
        });
    }

    fn right_lipsync_tab(&mut self, ui: &mut egui::Ui) {
        ui.strong("Automatic Lip-Sync");
        ui.add_space(4.0);

        ui.label("1. Text-to-Lip-Sync (Hindi / English)");
        ui.add(
            egui::TextEdit::multiline(&mut self.dialogue_input)
                .desired_rows(3)
                .hint_text("Namaste dosto!"),
        );
        if ui.button("Generate Lip-Sync From Text").clicked() {
            let events = generate_text_lipsync(&self.dialogue_input, 0.0, self.clip.duration);
            let count = events.len();
            self.clip.mouth_events = events;
            let active_id = self.active_char_id;
            if let Some(ch) = self.scene.character_mut(active_id) {
                ch.speech_text = self.dialogue_input.clone();
                ch.show_bubble = true;
            }
            self.status_msg = Some((format!("Generated {} lip-sync visemes from text!", count), false));
        }

        ui.add_space(12.0);
        ui.separator();
        ui.label("2. WAV Audio Auto Lip-Sync");
        ui.label(
            egui::RichText::new("Provide a 16-bit or 8-bit PCM .wav file. It will sync mouth + mux audio on MP4 export.")
                .small()
                .weak(),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.wav_path_input)
                .hint_text("C:\\path\\to\\voice.wav"),
        );
        if ui.button("Analyze WAV & Sync").clicked() {
            let p = PathBuf::from(self.wav_path_input.trim());
            match analyze_wav_lipsync(&p, self.clip.fps) {
                Ok((events, dur)) => {
                    let count = events.len();
                    self.clip.mouth_events = events;
                    self.clip.audio_path = Some(self.wav_path_input.trim().to_string());
                    self.clip.duration = dur.max(0.5);
                    self.current_time = 0.0;
                    self.status_msg = Some((format!("Synced {} visemes ({:.2}s WAV)!", count, dur), false));
                }
                Err(e) => self.status_msg = Some((e, true)),
            }
        }

        ui.add_space(12.0);
        ui.separator();
        ui.label(format!("Active Viseme Events: {}", self.clip.mouth_events.len()));
        if let Some(ref ap) = self.clip.audio_path {
            ui.label(egui::RichText::new(format!("Audio: {ap}")).small().weak());
        }
        if ui.button("Clear Lip-Sync Track").clicked() {
            self.clip.mouth_events.clear();
            self.clip.audio_path = None;
        }
    }

    fn bottom_timeline(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("timeline_panel")
            .resizable(false)
            .exact_height(110.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.strong("Timeline");
                    ui.separator();

                    let play_label = if self.playing { "⏸ Pause" } else { "▶ Play" };
                    if ui.button(play_label).clicked() {
                        if self.clip.keyframes.is_empty() && self.clip.mouth_events.is_empty() {
                            self.playing = false;
                        } else {
                            if !self.playing && self.current_time >= self.clip.duration - 0.01 {
                                self.current_time = 0.0;
                            }
                            self.playing = !self.playing;
                            self.last_tick = Some(Instant::now());
                        }
                    }

                    if ui.button("⏹ Stop").clicked() {
                        self.playing = false;
                        self.current_time = 0.0;
                        let active_id = self.active_char_id;
                        if let Some(ch) = self.scene.character_mut(active_id) {
                            if self.clip.keyframes.is_empty() {
                                ch.reset_pose();
                            } else {
                                self.clip.sample_into(0.0, ch);
                            }
                        }
                    }

                    ui.checkbox(&mut self.looping, "Loop");

                    let frame = (self.current_time * self.clip.fps).round() as i32;
                    ui.monospace(format!("{:.2}s/{:.2}s F{}", self.current_time, self.clip.duration, frame));

                    ui.separator();
                    if ui.button("◆ Key").clicked() {
                        self.playing = false;
                        self.record_keyframe_now();
                    }
                    if ui.button("✕ Del").clicked() {
                        self.playing = false;
                        self.clip.remove_near(self.current_time, 0.06);
                    }
                    egui::ComboBox::from_id_salt("easing_selector")
                        .width(74.0)
                        .selected_text(self.selected_easing.label())
                        .show_ui(ui, |ui| {
                            for &e in Easing::ALL {
                                ui.selectable_value(&mut self.selected_easing, e, e.label());
                            }
                        });
                    ui.checkbox(&mut self.auto_key, "Auto");

                    ui.separator();
                    ui.label("Preset:");
                    if ui.small_button("Wave").clicked() {
                        self.load_preset(demo_wave_clip);
                    }
                    if ui.small_button("Walk").clicked() {
                        self.load_preset(demo_walk_clip);
                    }
                    if ui.small_button("Talk").clicked() {
                        self.load_preset(demo_talk_clip);
                    }
                    if ui.small_button("Jump").clicked() {
                        self.load_preset(demo_jump_clip);
                    }
                    if ui.small_button("Clear").clicked() {
                        self.playing = false;
                        self.clip.keyframes.clear();
                    }
                    ui.label("Len:");
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.clip.duration)
                                .speed(0.1)
                                .range(0.5..=60.0)
                                .suffix("s"),
                        )
                        .changed()
                    {
                        self.current_time = self.current_time.clamp(0.0, self.clip.duration);
                    }
                });

                ui.add_space(6.0);
                self.draw_timeline_track(ui);
            });
    }

    fn load_preset<F: FnOnce(&crate::model::Character) -> AnimationClip>(&mut self, builder: F) {
        let active_id = self.active_char_id;
        if let Some(ch) = self.scene.character_mut(active_id) {
            self.clip = builder(ch);
            self.current_time = 0.0;
            self.clip.sample_into(0.0, ch);
            self.playing = true;
            self.last_tick = Some(Instant::now());
        }
    }

    fn draw_timeline_track(&mut self, ui: &mut egui::Ui) {
        let desired_size = Vec2::new(ui.available_width(), 50.0);
        let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        let track_rect = Rect::from_min_max(
            Pos2::new(rect.left() + 10.0, rect.top() + 4.0),
            Pos2::new(rect.right() - 10.0, rect.bottom() - 4.0),
        );

        painter.rect_filled(track_rect, 6.0, Color32::from_rgb(32, 36, 44));
        painter.rect_stroke(track_rect, 6.0, Stroke::new(1.0_f32, Color32::from_rgb(66, 74, 88)));

        let time_to_x = |t: f32| -> f32 {
            let frac = (t / self.clip.duration.max(0.1)).clamp(0.0, 1.0);
            track_rect.left() + frac * track_rect.width()
        };
        let x_to_time = |x: f32| -> f32 {
            let frac = ((x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
            frac * self.clip.duration
        };

        let step = if self.clip.duration <= 6.0 { 0.5 } else { 1.0 };
        let mut tick = 0.0_f32;
        while tick <= self.clip.duration + 0.001 {
            let x = time_to_x(tick);
            let is_major = (tick.fract()).abs() < 0.01 || (tick.fract() - 1.0).abs() < 0.01;
            let h = if is_major { 12.0 } else { 6.0 };
            painter.line_segment(
                [Pos2::new(x, track_rect.top()), Pos2::new(x, track_rect.top() + h)],
                Stroke::new(1.0_f32, Color32::from_rgb(100, 112, 130)),
            );
            if is_major {
                painter.text(
                    Pos2::new(x + 2.0, track_rect.top() + 2.0),
                    egui::Align2::LEFT_TOP,
                    format!("{:.0}s", tick),
                    egui::FontId::proportional(10.0),
                    Color32::from_rgb(160, 174, 194),
                );
            }
            tick += step;
        }

        if (response.clicked() || response.dragged()) && response.interact_pointer_pos().is_some() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.playing = false;
                self.current_time = x_to_time(pos.x);
                let active_id = self.active_char_id;
                if let Some(ch) = self.scene.character_mut(active_id) {
                    self.clip.sample_into(self.current_time, ch);
                }
            }
        }

        // Lip-sync viseme ticks along bottom edge
        for ev in &self.clip.mouth_events {
            let x = time_to_x(ev.time);
            painter.line_segment(
                [Pos2::new(x, track_rect.bottom() - 8.0), Pos2::new(x, track_rect.bottom() - 2.0)],
                Stroke::new(2.0_f32, Color32::from_rgb(245, 132, 184)),
            );
        }

        // Keyframe diamonds
        let cy = track_rect.center().y + 4.0;
        for kf in &self.clip.keyframes {
            let x = time_to_x(kf.time);
            let d = 7.0;
            let near_head = (kf.time - self.current_time).abs() < 0.03;
            let fill = if near_head {
                Color32::from_rgb(255, 206, 68)
            } else {
                Color32::from_rgb(92, 192, 255)
            };
            let stroke = Stroke::new(1.4_f32, Color32::from_rgb(20, 32, 48));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x, cy - d),
                    Pos2::new(x + d, cy),
                    Pos2::new(x, cy + d),
                    Pos2::new(x - d, cy),
                ],
                fill,
                stroke,
            ));
        }

        // Playhead
        let px = time_to_x(self.current_time);
        painter.line_segment(
            [Pos2::new(px, track_rect.top()), Pos2::new(px, track_rect.bottom())],
            Stroke::new(2.2_f32, Color32::from_rgb(255, 98, 72)),
        );
        painter.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(px - 6.0, track_rect.top()),
                Pos2::new(px + 6.0, track_rect.top()),
                Pos2::new(px, track_rect.top() + 8.0),
            ],
            Color32::from_rgb(255, 98, 72),
            Stroke::NONE,
        ));
    }

    fn center_viewport(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::from_rgb(28, 32, 38)))
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());

                let view = ViewTransform {
                    center: rect.center(),
                    pan: self.pan,
                    zoom: self.zoom,
                };

                let active_id = self.active_char_id;

                self.hovered_ik = None;
                if self.show_ik {
                    if let (Some(pointer), Some(ch)) = (response.hover_pos(), self.scene.character(active_id)) {
                        self.hovered_ik = hit_test_ik_handle(ch, &view, pointer);
                    }
                }

                if response.drag_started_by(egui::PointerButton::Primary) {
                    if let (Some(pointer), Some(ch)) =
                        (ui.input(|i| i.pointer.press_origin()), self.scene.character(active_id))
                    {
                        if self.show_ik {
                            if let Some(ik_idx) = hit_test_ik_handle(ch, &view, pointer) {
                                self.active_ik_drag = Some(ik_idx);
                                self.active_bone_drag = None;
                                self.selected_bone = Some(DEFAULT_IK_CHAINS[ik_idx].lower_id);
                                self.playing = false;
                            } else if self.show_bones {
                                if let Some(bid) = hit_test_bone(ch, &view, pointer) {
                                    self.active_bone_drag = Some(bid);
                                    self.active_ik_drag = None;
                                    self.selected_bone = Some(bid);
                                    self.playing = false;
                                }
                            }
                        } else if self.show_bones {
                            if let Some(bid) = hit_test_bone(ch, &view, pointer) {
                                self.active_bone_drag = Some(bid);
                                self.active_ik_drag = None;
                                self.selected_bone = Some(bid);
                                self.playing = false;
                            }
                        }
                    }
                }

                if response.clicked_by(egui::PointerButton::Primary) {
                    if let (Some(pointer), Some(ch)) = (response.interact_pointer_pos(), self.scene.character(active_id)) {
                        if self.show_ik {
                            if let Some(ik_idx) = hit_test_ik_handle(ch, &view, pointer) {
                                self.selected_bone = Some(DEFAULT_IK_CHAINS[ik_idx].lower_id);
                            } else if self.show_bones {
                                if let Some(bid) = hit_test_bone(ch, &view, pointer) {
                                    self.selected_bone = Some(bid);
                                }
                            }
                        } else if self.show_bones {
                            if let Some(bid) = hit_test_bone(ch, &view, pointer) {
                                self.selected_bone = Some(bid);
                            }
                        }
                    }
                }

                let mut pose_changed = false;
                if response.dragged_by(egui::PointerButton::Middle)
                    || response.dragged_by(egui::PointerButton::Secondary)
                {
                    self.pan += response.drag_delta() / self.zoom;
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    if let Some(ik_idx) = self.active_ik_drag {
                        if let (Some(pointer), Some(ch)) =
                            (response.interact_pointer_pos(), self.scene.character_mut(active_id))
                        {
                            let target_world = view.screen_to_world(pointer);
                            if solve_two_bone_ik(ch, &DEFAULT_IK_CHAINS[ik_idx], target_world) {
                                pose_changed = true;
                            }
                        }
                    } else if let Some(bone_id) = self.active_bone_drag {
                        if let (Some(pointer), Some(ch)) =
                            (response.interact_pointer_pos(), self.scene.character_mut(active_id))
                        {
                            let target_world = view.screen_to_world(pointer);
                            let target_fk = crate::rig::world_to_char_fk(ch, target_world);
                            let mut local_ch = ch.clone();
                            local_ch.root_position = Vec2f::ZERO;
                            local_ch.scale = 1.0;
                            local_ch.flip_x = false;
                            let world = solve_fk(&local_ch);
                            let parent_rot = ch
                                .bone(bone_id)
                                .and_then(|b| b.parent)
                                .and_then(|pid| world.get(&pid))
                                .map(|wt| wt.rotation)
                                .unwrap_or(0.0);
                            if let Some(bwt) = world.get(&bone_id) {
                                let dx = target_fk.x - bwt.position.x;
                                let dy = target_fk.y - bwt.position.y;
                                if dx * dx + dy * dy > 16.0 {
                                    let desired_world = dy.atan2(dx);
                                    if let Some(bone) = ch.bone_mut(bone_id) {
                                        let mut local = desired_world - parent_rot;
                                        while local - bone.rest_rotation > std::f32::consts::PI {
                                            local -= std::f32::consts::TAU;
                                        }
                                        while local - bone.rest_rotation < -std::f32::consts::PI {
                                            local += std::f32::consts::TAU;
                                        }
                                        bone.set_rotation_clamped(local);
                                        bone.enforce_constraints();
                                        pose_changed = true;
                                    }
                                }
                            }
                        }
                    } else {
                        self.pan += response.drag_delta() / self.zoom;
                    }
                }

                if response.drag_stopped() {
                    if (self.active_ik_drag.is_some() || self.active_bone_drag.is_some()) && self.auto_key {
                        self.record_keyframe_now();
                    }
                    self.active_ik_drag = None;
                    self.active_bone_drag = None;
                } else if pose_changed && self.auto_key {
                    self.record_keyframe_now();
                }

                if response.hovered() {
                    let scroll = ui.input(|i| i.raw_scroll_delta.y);
                    if scroll.abs() > 0.1 {
                        let factor = (1.0 + scroll * 0.0015).clamp(0.85, 1.15);
                        self.zoom = (self.zoom * factor).clamp(0.35, 3.5);
                    }
                }

                let draw_view = ViewTransform {
                    center: rect.center(),
                    pan: self.pan,
                    zoom: self.zoom,
                };

                let painter = ui.painter_at(rect);
                draw_scene(
                    &painter,
                    rect,
                    &self.scene,
                    &draw_view,
                    Some(self.active_char_id),
                    self.show_bones,
                    self.show_ik,
                    self.selected_bone,
                    self.active_ik_drag,
                    self.hovered_ik,
                );

                painter.text(
                    Pos2::new(rect.left() + 12.0, rect.top() + 10.0),
                    egui::Align2::LEFT_TOP,
                    "Drag green rings for 2-Bone IK · Drag bones to rotate · Use Scene/Char/Lip-Sync tabs for full studio",
                    egui::FontId::proportional(13.0),
                    Color32::from_rgba_unmultiplied(24, 34, 48, 210),
                );
            });
    }
}
