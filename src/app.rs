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
    blank_scene, demo_scene, preset_chintu, preset_dada, preset_meera, preset_raju, preset_ramesh,
    preset_sita, ColorRgba, Expression, HairStyle, MouthShape, OutfitKind, PlaceKind, Prop,
    PropKind, Scene, SpriteLayer, Stroke2D, Vec2f,
};
use crate::project::{load_project, save_project, ProjectFile};
use crate::renderer::{draw_scene, hit_test_bone, hit_test_ik_handle, TextureCache, ViewTransform};
use crate::rig::{solve_fk, solve_fk_local, solve_two_bone_ik};
use crate::story::demo_jungle_dhaba_story;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolMode {
    Pose,
    Draw,
    Erase,
    MoveSprite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeftTab {
    Layers,
    Rig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightTab {
    Bone,
    Sprite,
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
    tool_mode: ToolMode,
    left_tab: LeftTab,
    right_tab: RightTab,
    show_bones: bool,
    show_ik: bool,
    selected_bone: Option<u32>,
    selected_sprite: Option<u32>,
    active_ik_drag: Option<usize>,
    active_bone_drag: Option<u32>,
    active_stroke_id: Option<u32>,
    hovered_ik: Option<usize>,
    pan: Vec2,
    zoom: f32,

    // Grease Pencil / Draw settings
    brush_color: [u8; 4],
    brush_size: f32,
    draw_on_selected_bone: bool,

    // Custom Sprite / BG Import inputs
    bg_path_input: String,
    sprite_path_input: String,
    attach_sprite_to_bone: bool,
    new_bone_name: String,

    // Texture cache for live PNG/JPG rendering
    tex_cache: TextureCache,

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

    new_prop_kind: PropKind,
    status_msg: Option<(String, bool)>,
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
            show_ik: true,
            selected_bone: Some(7),
            selected_sprite: None,
            active_ik_drag: None,
            active_bone_drag: None,
            active_stroke_id: None,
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
            tex_cache: TextureCache::default(),
            clip: AnimationClip::new("Animation 1", 3.0),
            current_time: 0.0,
            playing: false,
            looping: true,
            auto_key: false,
            selected_easing: Easing::Smooth,
            last_tick: None,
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
        self.advance_playback(ctx);

        // Ctrl+Z undo last freehand stroke
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
            if self.scene.strokes.pop().is_some() {
                self.status_msg = Some(("Undid last drawing stroke.".into(), false));
            }
        }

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
            // Row 1: Blender-style Tool Switcher + Viewport controls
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
                ui.checkbox(&mut self.show_bones, "Bones");
                ui.checkbox(&mut self.show_ik, "IK");

                if ui.button("New Blank").clicked() {
                    self.playing = false;
                    self.scene = blank_scene();
                    self.active_char_id = 1;
                    self.selected_bone = Some(1);
                    self.selected_sprite = None;
                    self.clip = AnimationClip::new("Animation 1", 4.0);
                    self.current_time = 0.0;
                    self.pan = Vec2::ZERO;
                    self.zoom = 1.0;
                    self.status_msg = Some(("Created blank canvas! Draw or import PNG sprites & add bones.".into(), false));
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

            // Row 2: Project Save/Load + MP4 Export
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Project:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.project_path)
                        .desired_width(175.0)
                        .hint_text("project.cartoon.json"),
                );
                if ui.button("Save").clicked() {
                    let path = PathBuf::from(self.project_path.trim());
                    let project = ProjectFile::new(self.scene.clone(), self.clip.clone());
                    self.status_msg = Some(match save_project(&path, &project) {
                        Ok(()) => (format!("Saved: {}", path.display()), false),
                        Err(e) => (e, true),
                    });
                }
                if ui.button("Load").clicked() {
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
                            self.bg_path_input = self.scene.bg_image_path.clone().unwrap_or_default();
                            self.status_msg = Some((
                                format!("Loaded: {} ({} keys)", path.display(), self.clip.keyframes.len()),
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
                                self.scene.apply_place(place);
                            }
                        }
                    });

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
                        egui::Button::new(if is_exporting { "Rendering..." } else { "Export MP4" }),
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

    fn left_panel(&mut self, ctx: &egui::Context) {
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
            // 1. Custom Background Image Import (Dream Toon painted backgrounds!)
            ui.strong("Background Image (PNG / JPG)");
            ui.add(
                egui::TextEdit::singleline(&mut self.bg_path_input)
                    .hint_text("C:\\art\\bg.png"),
            );
            ui.horizontal(|ui| {
                if ui.small_button("Set BG").clicked() {
                    let p = self.bg_path_input.trim().to_string();
                    if p.is_empty() {
                        self.scene.bg_image_path = None;
                    } else if self.tex_cache.get_or_load(ctx, &p).is_some() {
                        self.scene.bg_image_path = Some(p.clone());
                        self.status_msg = Some((format!("BG loaded: {p}"), false));
                    } else {
                        self.status_msg = Some((format!("Could not load image: {p}"), true));
                    }
                }
                if ui.small_button("Clear BG").clicked() {
                    self.scene.bg_image_path = None;
                    self.bg_path_input.clear();
                }
            });

            ui.add_space(8.0);
            ui.separator();

            // 2. Custom PNG/JPG Cutout Sprite Layers (attachable to ANY bone!)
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
                    self.scene.sprites.push(SpriteLayer {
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
                    });
                    self.selected_sprite = Some(id);
                    self.right_tab = RightTab::Sprite;
                    self.status_msg = Some(("Imported PNG sprite! Drag it or edit in Sprite tab.".into(), false));
                } else {
                    self.status_msg = Some((format!("Could not load sprite: {p}"), true));
                }
            }

            let mut remove_sprite: Option<u32> = None;
            for sp in &mut self.scene.sprites {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut sp.visible, "");
                    let sel = self.selected_sprite == Some(sp.id);
                    let tag = if sp.bone_id.is_some() { "🦴" } else { "🖼" };
                    if ui.selectable_label(sel, format!("{tag} {}", sp.name)).clicked() {
                        self.selected_sprite = Some(sp.id);
                        self.right_tab = RightTab::Sprite;
                    }
                    if ui.small_button("✕").clicked() {
                        remove_sprite = Some(sp.id);
                    }
                });
            }
            if let Some(id) = remove_sprite {
                self.scene.sprites.retain(|s| s.id != id);
                if self.selected_sprite == Some(id) {
                    self.selected_sprite = None;
                }
            }

            ui.add_space(8.0);
            ui.separator();

            // 3. Freehand Drawings summary
            ui.strong(format!("Drawings ({} strokes)", self.scene.strokes.len()));
            ui.horizontal(|ui| {
                if ui.small_button("Undo").clicked() {
                    self.scene.strokes.pop();
                }
                if ui.small_button("Clear All").clicked() {
                    self.scene.strokes.clear();
                }
            });

            ui.add_space(8.0);
            ui.separator();

            // 4. Built-in Character Toggle & Characters list
            ui.checkbox(&mut self.scene.show_builtin_shapes, "Show Built-in Body Shapes");
            ui.strong("Characters / Rigs");
            let mut remove_char: Option<u32> = None;
            for ch in &self.scene.characters {
                ui.horizontal(|ui| {
                    let active = self.active_char_id == ch.id;
                    if ui.selectable_label(active, format!("👤 {}", ch.name)).clicked() {
                        self.active_char_id = ch.id;
                        self.selected_bone = ch.bones.first().map(|b| b.id);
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

            ui.horizontal_wrapped(|ui| {
                if ui.small_button("+ Chintu").clicked() {
                    let id = self.scene.next_character_id();
                    self.scene.characters.push(preset_chintu(id, Vec2f::new(0.0, 45.0)));
                    self.active_char_id = id;
                }
                if ui.small_button("+ Meera").clicked() {
                    let id = self.scene.next_character_id();
                    let mut m = preset_meera(id, Vec2f::new(130.0, 45.0));
                    m.flip_x = true;
                    self.scene.characters.push(m);
                    self.active_char_id = id;
                }
                if ui.small_button("+ Raju").clicked() {
                    let id = self.scene.next_character_id();
                    self.scene.characters.push(preset_raju(id, Vec2f::new(-130.0, 45.0)));
                    self.active_char_id = id;
                }
                if ui.small_button("+ Ramesh").clicked() {
                    let id = self.scene.next_character_id();
                    self.scene.characters.push(preset_ramesh(id, Vec2f::new(-20.0, 46.0)));
                    self.active_char_id = id;
                }
                if ui.small_button("+ Sita").clicked() {
                    let id = self.scene.next_character_id();
                    let mut s = preset_sita(id, Vec2f::new(140.0, 52.0));
                    s.flip_x = true;
                    self.scene.characters.push(s);
                    self.active_char_id = id;
                }
                if ui.small_button("+ Dada").clicked() {
                    let id = self.scene.next_character_id();
                    let mut d = preset_dada(id, Vec2f::new(260.0, 56.0));
                    d.flip_x = true;
                    self.scene.characters.push(d);
                    self.active_char_id = id;
                }
            });
            if ui.button("Load Demo: Jungle Dhaba").clicked() {
                let st = demo_jungle_dhaba_story();
                if let Some(shot) = st.shots.into_iter().next() {
                    self.playing = false;
                    self.scene = shot.scene;
                    self.active_char_id = self.scene.characters.first().map(|c| c.id).unwrap_or(1);
                    if let Some(c) = shot.character_clips.get(&self.active_char_id) {
                        self.clip = c.clone();
                    }
                    self.current_time = 0.0;
                    self.status_msg = Some(("Loaded Jungle Dhaba demo scene!".into(), false));
                }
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

            ui.add_space(8.0);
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
        ui.strong("Custom Bone Armature");
        ui.add(egui::TextEdit::singleline(&mut self.new_bone_name).hint_text("Bone name"));
        ui.horizontal(|ui| {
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
                }
            }
            if ui.small_button("+ Root Bone").clicked() {
                if let Some(ch) = self.scene.character_mut(active_id) {
                    let new_id = ch.add_custom_bone("Root Bone", None, 55.0);
                    self.selected_bone = Some(new_id);
                    self.right_tab = RightTab::Bone;
                }
            }
            if ui.small_button("Delete").clicked() {
                if let Some(bid) = self.selected_bone {
                    if let Some(ch) = self.scene.character_mut(active_id) {
                        if ch.delete_bone(bid) {
                            self.selected_bone = ch.bones.first().map(|b| b.id);
                        }
                    }
                }
            }
        });
        ui.separator();

        if let Some(ch) = self.scene.character(active_id) {
            ui.label(egui::RichText::new(format!("{} ({} bones)", ch.name, ch.bones.len())).weak());
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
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
        if let Some(ch) = self.scene.character_mut(active_id) {
            if let Some(lower_id) = selected_lower {
                if let Some(parent_id) = ch.bone(lower_id).and_then(|b| b.parent) {
                    let cname = format!(
                        "{} IK",
                        ch.bone(lower_id).map(|b| b.name.as_str()).unwrap_or("Chain")
                    );
                    ui.horizontal(|ui| {
                        if ui.small_button("+ Add IK (CCW)").clicked() {
                            if ch.add_ik_chain(&cname, parent_id, lower_id, 1.0) {
                                self.status_msg = Some((format!("Added IK: {cname}"), false));
                            }
                        }
                        if ui.small_button("+ Add IK (CW)").clicked() {
                            if ch.add_ik_chain(&cname, parent_id, lower_id, -1.0) {
                                self.status_msg = Some((format!("Added IK: {cname}"), false));
                            }
                        }
                    });
                } else {
                    ui.label(egui::RichText::new("Select a child bone to create an IK chain.").small().weak());
                }
            }

            let mut remove_idx: Option<usize> = None;
            for (idx, chain) in ch.ik_chains.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let dir_label = if chain.bend_sign >= 0.0 { "CCW" } else { "CW" };
                    ui.label(format!("{} ({}→{})", chain.name, chain.upper_id, chain.lower_id));
                    if ui.small_button(dir_label).clicked() {
                        chain.bend_sign = -chain.bend_sign;
                    }
                    if ui.small_button("✕").clicked() {
                        remove_idx = Some(idx);
                    }
                });
            }
            if let Some(idx) = remove_idx {
                ch.remove_ik_chain(idx);
                if self.active_ik_drag == Some(idx) {
                    self.active_ik_drag = None;
                }
            }
        }
    }

    fn right_panel(&mut self, ctx: &egui::Context) {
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

        let mut pose_changed = false;
        let active_id = self.active_char_id;
        let Some(ch) = self.scene.character_mut(active_id) else {
            return;
        };
        let Some(bone) = ch.bone_mut(bone_id) else {
            ui.label("Bone not found.");
            return;
        };

        ui.label("Rename:");
        ui.text_edit_singleline(&mut bone.name);
        ui.label(egui::RichText::new(format!("Bone ID: {}", bone.id)).weak());
        ui.add_space(6.0);

        let min_deg = bone.min_rotation.to_degrees();
        let max_deg = bone.max_rotation.to_degrees();
        let mut deg = bone.local.rotation.to_degrees().clamp(min_deg, max_deg);
        ui.label("Local Rotation (limited)");
        if ui.add(egui::Slider::new(&mut deg, min_deg..=max_deg).suffix("°")).changed() {
            bone.set_rotation_clamped(deg.to_radians());
            pose_changed = true;
        }

        ui.horizontal(|ui| {
            let mut mn = min_deg;
            let mut mx = max_deg;
            ui.label("Min");
            if ui.add(egui::DragValue::new(&mut mn).speed(1.0).suffix("°")).changed() {
                bone.min_rotation = mn.min(mx - 1.0).to_radians();
            }
            ui.label("Max");
            if ui.add(egui::DragValue::new(&mut mx).speed(1.0).suffix("°")).changed() {
                bone.max_rotation = mx.max(mn + 1.0).to_radians();
            }
        });

        ui.add_space(6.0);
        ui.checkbox(&mut bone.pin_position, "Pin to Parent Socket");
        if bone.pin_position {
            bone.local.position = bone.rest_position;
        } else {
            ui.horizontal(|ui| {
                ui.label("X");
                if ui.add(egui::DragValue::new(&mut bone.local.position.x).speed(1.0)).changed() {
                    bone.rest_position.x = bone.local.position.x;
                }
                ui.label("Y");
                if ui.add(egui::DragValue::new(&mut bone.local.position.y).speed(1.0)).changed() {
                    bone.rest_position.y = bone.local.position.y;
                }
            });
        }

        ui.add_space(6.0);
        ui.add(egui::Slider::new(&mut bone.length, 10.0..=220.0).text("Length"));
        if ui.button("Reset This Bone").clicked() {
            bone.local.position = bone.rest_position;
            bone.set_rotation_clamped(bone.rest_rotation);
            pose_changed = true;
        }

        if pose_changed && self.auto_key {
            self.record_keyframe_now();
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

        let Some(sp) = self.scene.sprites.iter_mut().find(|s| s.id == sprite_id) else {
            ui.label("Sprite not found.");
            return;
        };

        ui.label("Name:");
        ui.text_edit_singleline(&mut sp.name);
        ui.label("File Path:");
        if ui.text_edit_singleline(&mut sp.path).lost_focus() {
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
                if ui.selectable_label(sp.bone_id.is_none(), "Free (World Layer)").clicked() {
                    sp.bone_id = None;
                    sp.character_id = None;
                }
                for (bid, bname) in &bone_options {
                    if ui.selectable_label(sp.bone_id == Some(*bid), bname).clicked() {
                        sp.bone_id = Some(*bid);
                        sp.character_id = Some(active_id);
                    }
                }
            });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Offset X");
            ui.add(egui::DragValue::new(&mut sp.offset.x).speed(1.5));
            ui.label("Y");
            ui.add(egui::DragValue::new(&mut sp.offset.y).speed(1.5));
        });
        let mut deg = sp.rotation.to_degrees();
        if ui.add(egui::Slider::new(&mut deg, -180.0..=180.0).text("Rotation°")).changed() {
            sp.rotation = deg.to_radians();
        }
        ui.add(egui::Slider::new(&mut sp.scale, 0.05..=3.0).text("Scale"));
        ui.add(egui::Slider::new(&mut sp.opacity, 0.0..=1.0).text("Opacity"));
        ui.add(egui::DragValue::new(&mut sp.z_order).prefix("Layer Z: "));
        ui.horizontal(|ui| {
            ui.checkbox(&mut sp.flip_x, "Flip X");
            ui.checkbox(&mut sp.visible, "Visible");
        });
    }

    fn right_character_tab(&mut self, ui: &mut egui::Ui) {
        let active_id = self.active_char_id;
        let Some(ch) = self.scene.character_mut(active_id) else {
            return;
        };

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label("Name:");
            ui.text_edit_singleline(&mut ch.name);

            ui.horizontal(|ui| {
                ui.label("X");
                if ui.add(egui::DragValue::new(&mut ch.root_position.x).speed(2.0)).changed() {
                    ch.rest_root_position.x = ch.root_position.x;
                }
                ui.label("Y");
                if ui.add(egui::DragValue::new(&mut ch.root_position.y).speed(2.0)).changed() {
                    ch.rest_root_position.y = ch.root_position.y;
                }
            });

            ui.add(egui::Slider::new(&mut ch.scale, 0.4..=2.0).text("Scale"));
            ui.checkbox(&mut ch.flip_x, "Flip Horizontal");

            ui.separator();
            ui.strong("Expression & Outfit");
            egui::ComboBox::from_id_salt("expr_style_sel")
                .selected_text(ch.expression.label())
                .show_ui(ui, |ui| {
                    for &ex in Expression::ALL {
                        ui.selectable_value(&mut ch.expression, ex, ex.label());
                    }
                });
            egui::ComboBox::from_id_salt("outfit_style_sel")
                .selected_text(ch.outfit.label())
                .show_ui(ui, |ui| {
                    for &o in OutfitKind::ALL {
                        ui.selectable_value(&mut ch.outfit, o, o.label());
                    }
                });
            egui::ComboBox::from_id_salt("hair_style_sel")
                .selected_text(ch.hair_style.label())
                .show_ui(ui, |ui| {
                    for &h in HairStyle::ALL {
                        ui.selectable_value(&mut ch.hair_style, h, h.label());
                    }
                });
            ui.horizontal(|ui| {
                ui.checkbox(&mut ch.has_mustache, "Mustache");
                ui.checkbox(&mut ch.has_beard, "Beard");
                ui.checkbox(&mut ch.has_bindi, "Bindi");
            });
            ui.horizontal(|ui| {
                ui.label("Mouth:");
                egui::ComboBox::from_id_salt("mouth_selector")
                    .selected_text(ch.mouth_shape.label())
                    .show_ui(ui, |ui| {
                        for &shape in MouthShape::ALL {
                            ui.selectable_value(&mut ch.mouth_shape, shape, shape.label());
                        }
                    });
                ui.checkbox(&mut ch.blinking, "Blink");
            });

            let mut hc = [ch.hair_color.r, ch.hair_color.g, ch.hair_color.b];
            ui.horizontal(|ui| {
                ui.label("Hair Color:");
                if ui.color_edit_button_srgb(&mut hc).changed() {
                    ch.hair_color = ColorRgba::rgb(hc[0], hc[1], hc[2]);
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
                    }
                });
            }

            ui.separator();
            ui.checkbox(&mut ch.show_bubble, "Show Speech Bubble");
            ui.add(egui::TextEdit::multiline(&mut ch.speech_text).desired_rows(2));
        });
    }

    fn right_lipsync_tab(&mut self, ui: &mut egui::Ui) {
        ui.strong("Automatic Lip-Sync");
        ui.label("1. Text-to-Lip-Sync (Hindi / English)");
        ui.add(egui::TextEdit::multiline(&mut self.dialogue_input).desired_rows(3));
        if ui.button("Generate From Text").clicked() {
            let events = generate_text_lipsync(&self.dialogue_input, 0.0, self.clip.duration);
            let count = events.len();
            self.clip.mouth_events = events;
            let active_id = self.active_char_id;
            if let Some(ch) = self.scene.character_mut(active_id) {
                ch.speech_text = self.dialogue_input.clone();
                ch.show_bubble = true;
            }
            self.status_msg = Some((format!("Generated {} lip-sync visemes!", count), false));
        }

        ui.add_space(10.0);
        ui.separator();
        ui.label("2. WAV Audio Auto Lip-Sync");
        ui.add(egui::TextEdit::singleline(&mut self.wav_path_input).hint_text("C:\\voice.wav"));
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
        ui.add_space(8.0);
        ui.label(format!("Viseme Events: {}", self.clip.mouth_events.len()));
        if ui.button("Clear Lip-Sync").clicked() {
            self.clip.mouth_events.clear();
            self.clip.audio_path = None;
        }
    }

    fn bottom_timeline(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("timeline_panel")
            .resizable(false)
            .exact_height(108.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.strong("Timeline");
                    ui.separator();
                    let play_label = if self.playing { "⏸ Pause" } else { "▶ Play" };
                    if ui.button(play_label).clicked() {
                        if !self.clip.keyframes.is_empty() || !self.clip.mouth_events.is_empty() {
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
                    if ui.small_button("Wave").clicked() { self.load_preset(demo_wave_clip); }
                    if ui.small_button("Walk").clicked() { self.load_preset(demo_walk_clip); }
                    if ui.small_button("Talk").clicked() { self.load_preset(demo_talk_clip); }
                    if ui.small_button("Jump").clicked() { self.load_preset(demo_jump_clip); }
                    if ui.small_button("Clear").clicked() {
                        self.playing = false;
                        self.clip.keyframes.clear();
                    }
                    if ui.add(egui::DragValue::new(&mut self.clip.duration).speed(0.1).range(0.5..=60.0).suffix("s")).changed() {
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
        let desired_size = Vec2::new(ui.available_width(), 48.0);
        let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        let track_rect = Rect::from_min_max(
            Pos2::new(rect.left() + 10.0, rect.top() + 4.0),
            Pos2::new(rect.right() - 10.0, rect.bottom() - 4.0),
        );
        painter.rect_filled(track_rect, 6.0, Color32::from_rgb(32, 36, 44));
        painter.rect_stroke(track_rect, 6.0, Stroke::new(1.0_f32, Color32::from_rgb(66, 74, 88)));

        let time_to_x = |t: f32| track_rect.left() + (t / self.clip.duration.max(0.1)).clamp(0.0, 1.0) * track_rect.width();
        let x_to_time = |x: f32| ((x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0) * self.clip.duration;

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

        for ev in &self.clip.mouth_events {
            let x = time_to_x(ev.time);
            painter.line_segment(
                [Pos2::new(x, track_rect.bottom() - 8.0), Pos2::new(x, track_rect.bottom() - 2.0)],
                Stroke::new(2.0_f32, Color32::from_rgb(245, 132, 184)),
            );
        }

        let cy = track_rect.center().y + 4.0;
        for kf in &self.clip.keyframes {
            let x = time_to_x(kf.time);
            let fill = if (kf.time - self.current_time).abs() < 0.03 {
                Color32::from_rgb(255, 206, 68)
            } else {
                Color32::from_rgb(92, 192, 255)
            };
            painter.add(egui::Shape::convex_polygon(
                vec![Pos2::new(x, cy - 7.0), Pos2::new(x + 7.0, cy), Pos2::new(x, cy + 7.0), Pos2::new(x - 7.0, cy)],
                fill,
                Stroke::new(1.4_f32, Color32::from_rgb(20, 32, 48)),
            ));
        }

        let px = time_to_x(self.current_time);
        painter.line_segment([Pos2::new(px, track_rect.top()), Pos2::new(px, track_rect.bottom())], Stroke::new(2.2_f32, Color32::from_rgb(255, 98, 72)));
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

                // Middle/Right drag always pans camera regardless of active tool
                if response.dragged_by(egui::PointerButton::Middle)
                    || response.dragged_by(egui::PointerButton::Secondary)
                {
                    self.pan += response.drag_delta() / self.zoom;
                } else {
                    match self.tool_mode {
                        ToolMode::Draw => self.handle_draw_tool(&response, &view, active_id),
                        ToolMode::Erase => self.handle_erase_tool(&response, &view),
                        ToolMode::MoveSprite => self.handle_move_sprite_tool(&response, &view),
                        ToolMode::Pose => self.handle_pose_tool(ui, &response, &view, active_id),
                    }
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

                let time_sec = if self.playing {
                    self.current_time
                } else {
                    ctx.input(|i| i.time as f32)
                };
                // Keep animated fire/steam/clouds alive in editor for animated scenes
                if self.scene.place == PlaceKind::JungleVillage
                    || self.scene.props.iter().any(|p| matches!(p.kind, PropKind::Chulha | PropKind::ClayPot))
                {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }

                let painter = ui.painter_at(rect);
                draw_scene(
                    ctx,
                    &painter,
                    rect,
                    &self.scene,
                    &draw_view,
                    time_sec,
                    &mut self.tex_cache,
                    Some(self.active_char_id),
                    self.show_bones,
                    self.show_ik,
                    self.selected_bone,
                    self.selected_sprite,
                    self.active_ik_drag,
                    self.hovered_ik,
                );

                let hint = match self.tool_mode {
                    ToolMode::Pose => "Pose/IK: Drag green rings for 2-Bone IK · Drag bones to rotate · Drag empty canvas to pan",
                    ToolMode::Draw => "Draw Mode: Drag on canvas to paint freehand vector strokes (Ctrl+Z undo)",
                    ToolMode::Erase => "Erase Mode: Drag over drawn strokes to erase them",
                    ToolMode::MoveSprite => "Move Sprite Mode: Drag to reposition the selected PNG sprite layer",
                };
                painter.text(
                    Pos2::new(rect.left() + 12.0, rect.top() + 10.0),
                    egui::Align2::LEFT_TOP,
                    hint,
                    egui::FontId::proportional(13.0),
                    Color32::from_rgba_unmultiplied(24, 34, 48, 220),
                );
            });
    }

    fn handle_draw_tool(&mut self, response: &egui::Response, view: &ViewTransform, active_id: u32) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let wp = view.screen_to_world(pos);
                let (cid, bid, local_pt) = if self.draw_on_selected_bone {
                    if let (Some(bid), Some(ch)) = (self.selected_bone, self.scene.character(active_id)) {
                        let world = solve_fk(ch);
                        if let Some(wt) = world.get(&bid) {
                            let lp = world_to_bone_local(wt, wp);
                            (Some(active_id), Some(bid), lp)
                        } else {
                            (None, None, wp)
                        }
                    } else {
                        (None, None, wp)
                    }
                } else {
                    (None, None, wp)
                };

                let id = self.scene.next_stroke_id();
                self.scene.strokes.push(Stroke2D {
                    id,
                    bone_id: bid,
                    character_id: cid,
                    color: ColorRgba::rgba(
                        self.brush_color[0],
                        self.brush_color[1],
                        self.brush_color[2],
                        self.brush_color[3],
                    ),
                    thickness: self.brush_size,
                    points: vec![local_pt],
                    z_order: id as i32,
                });
                self.active_stroke_id = Some(id);
            }
        } else if response.dragged_by(egui::PointerButton::Primary) {
            if let (Some(sid), Some(pos)) = (self.active_stroke_id, response.interact_pointer_pos()) {
                let wp = view.screen_to_world(pos);
                // Compute point in stroke's own space
                let target_info = self
                    .scene
                    .strokes
                    .iter()
                    .find(|s| s.id == sid)
                    .map(|s| (s.character_id, s.bone_id));
                let pt = match target_info {
                    Some((Some(cid), Some(bid))) => self
                        .scene
                        .character(cid)
                        .and_then(|c| solve_fk(c).get(&bid).copied())
                        .map(|wt| world_to_bone_local(&wt, wp))
                        .unwrap_or(wp),
                    _ => wp,
                };
                if let Some(stroke) = self.scene.strokes.iter_mut().find(|s| s.id == sid) {
                    if stroke
                        .points
                        .last()
                        .map(|p| ((p.x - pt.x).powi(2) + (p.y - pt.y).powi(2)) > 4.0)
                        .unwrap_or(true)
                    {
                        stroke.points.push(pt);
                    }
                }
            }
        }
        if response.drag_stopped() {
            self.active_stroke_id = None;
        }
    }

    fn handle_erase_tool(&mut self, response: &egui::Response, view: &ViewTransform) {
        if (response.clicked_by(egui::PointerButton::Primary) || response.dragged_by(egui::PointerButton::Primary))
            && response.interact_pointer_pos().is_some()
        {
            let pointer_s = response.interact_pointer_pos().unwrap();
            let radius = 16.0;
            let mut worlds = std::collections::HashMap::new();
            for ch in &self.scene.characters {
                worlds.insert(ch.id, solve_fk(ch));
            }
            self.scene.strokes.retain(|st| {
                let bwt = match (st.character_id, st.bone_id) {
                    (Some(cid), Some(bid)) => worlds.get(&cid).and_then(|w| w.get(&bid)),
                    _ => None,
                };
                !st.points.iter().any(|&p| {
                    let wp = bwt.map(|wt| wt.transform_point(p)).unwrap_or(p);
                    view.world_to_screen(wp).distance(pointer_s) <= radius
                })
            });
        }
    }

    fn handle_move_sprite_tool(&mut self, response: &egui::Response, view: &ViewTransform) {
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(sid) = self.selected_sprite {
                let d = response.drag_delta() / view.zoom;
                if let Some(sp) = self.scene.sprites.iter_mut().find(|s| s.id == sid) {
                    sp.offset.x += d.x;
                    sp.offset.y += d.y;
                }
            } else {
                self.pan += response.drag_delta() / self.zoom;
            }
        }
    }

    fn handle_pose_tool(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        view: &ViewTransform,
        active_id: u32,
    ) {
        self.hovered_ik = None;
        if self.show_ik {
            if let (Some(pointer), Some(ch)) = (response.hover_pos(), self.scene.character(active_id)) {
                self.hovered_ik = hit_test_ik_handle(ch, view, pointer);
            }
        }

        if response.drag_started_by(egui::PointerButton::Primary) {
            if let (Some(pointer), Some(ch)) =
                (ui.input(|i| i.pointer.press_origin()), self.scene.character(active_id))
            {
                if self.show_ik {
                    if let Some(ik_idx) = hit_test_ik_handle(ch, view, pointer) {
                        self.active_ik_drag = Some(ik_idx);
                        self.active_bone_drag = None;
                        self.selected_bone = ch.ik_chains.get(ik_idx).map(|c| c.lower_id);
                        self.playing = false;
                    } else if self.show_bones {
                        if let Some(bid) = hit_test_bone(ch, view, pointer) {
                            self.active_bone_drag = Some(bid);
                            self.active_ik_drag = None;
                            self.selected_bone = Some(bid);
                            self.playing = false;
                        }
                    }
                } else if self.show_bones {
                    if let Some(bid) = hit_test_bone(ch, view, pointer) {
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
                    if let Some(ik_idx) = hit_test_ik_handle(ch, view, pointer) {
                        self.selected_bone = ch.ik_chains.get(ik_idx).map(|c| c.lower_id);
                    } else if self.show_bones {
                        if let Some(bid) = hit_test_bone(ch, view, pointer) {
                            self.selected_bone = Some(bid);
                        }
                    }
                } else if self.show_bones {
                    if let Some(bid) = hit_test_bone(ch, view, pointer) {
                        self.selected_bone = Some(bid);
                    }
                }
            }
        }

        let mut pose_changed = false;
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(ik_idx) = self.active_ik_drag {
                if let (Some(pointer), Some(ch)) = (response.interact_pointer_pos(), self.scene.character_mut(active_id)) {
                    let target_world = view.screen_to_world(pointer);
                    if let Some(chain) = ch.ik_chains.get(ik_idx).cloned() {
                        if solve_two_bone_ik(ch, &chain, target_world) {
                            pose_changed = true;
                        }
                    }
                }
            } else if let Some(bone_id) = self.active_bone_drag {
                if let (Some(pointer), Some(ch)) = (response.interact_pointer_pos(), self.scene.character_mut(active_id)) {
                    let target_world = view.screen_to_world(pointer);
                    let target_fk = crate::rig::world_to_char_fk(ch, target_world);
                    let world = solve_fk_local(ch);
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
    }
}

fn world_to_bone_local(wt: &crate::rig::WorldTransform, p: Vec2f) -> Vec2f {
    let px = if wt.flip_x { 2.0 * wt.origin_x - p.x } else { p.x };
    let dx = (px - wt.position.x) / wt.scale.x.max(0.01);
    let dy = (p.y - wt.position.y) / wt.scale.y.max(0.01);
    let (s, c) = (-wt.rotation).sin_cos();
    Vec2f::new(dx * c - dy * s, dx * s + dy * c)
}
