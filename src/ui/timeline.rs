use std::time::Instant;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

use crate::anim::{demo_jump_clip, demo_talk_clip, demo_walk_clip, demo_wave_clip, Easing};
use crate::export::apply_character_clips;
use crate::history::EditAction;

use super::CartoonApp;

impl CartoonApp {
    pub(super) fn bottom_timeline(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("timeline_panel")
            .resizable(false)
            .exact_height(108.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.strong("Timeline");
                    if let Some(ch) = self.scene.character(self.active_char_id) {
                        ui.label(egui::RichText::new(format!("[{}]", ch.name)).weak());
                    }
                    ui.separator();

                    let play_label = if self.playing {
                        "⏸ Pause"
                    } else {
                        "▶ Play"
                    };
                    if ui.button(play_label).clicked() && self.has_any_animation() {
                        if !self.playing && self.current_time >= self.duration - 0.01 {
                            self.current_time = 0.0;
                        }
                        self.playing = !self.playing;
                        self.last_tick = Some(Instant::now());
                    }
                    if ui.button("⏹ Stop").clicked() {
                        self.playing = false;
                        self.current_time = 0.0;
                        if self.has_any_animation() {
                            apply_character_clips(&mut self.scene, &self.clips, 0.0);
                        } else {
                            for ch in &mut self.scene.characters {
                                ch.reset_pose();
                            }
                        }
                    }
                    ui.checkbox(&mut self.looping, "Loop");
                    let frame = (self.current_time * self.fps).round() as i32;
                    ui.monospace(format!(
                        "{:.2}s/{:.2}s F{}",
                        self.current_time, self.duration, frame
                    ));

                    ui.separator();
                    if ui.button("◆ Key").clicked() {
                        self.playing = false;
                        self.record_keyframe_now();
                    }
                    if ui.button("✕ Del").clicked() {
                        self.playing = false;
                        let active_id = self.active_char_id;
                        let t = self.current_time;
                        if let Some(clip) = self.clips.get_mut(&active_id) {
                            if let Some((idx, _)) = clip
                                .keyframes
                                .iter()
                                .enumerate()
                                .min_by(|(_, a), (_, b)| {
                                    (a.time - t)
                                        .abs()
                                        .partial_cmp(&(b.time - t).abs())
                                        .unwrap_or(std::cmp::Ordering::Equal)
                                })
                                .filter(|(_, kf)| (kf.time - t).abs() <= 0.06)
                            {
                                let keyframe = clip.keyframes.remove(idx);
                                self.push_history(EditAction::DeleteKeyframe {
                                    char_id: active_id,
                                    index: idx,
                                    keyframe,
                                });
                            }
                        }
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
                        let mut cleared = false;
                        if let Some(c) = self.clips.get_mut(&self.active_char_id) {
                            if !c.keyframes.is_empty() {
                                c.keyframes.clear();
                                cleared = true;
                            }
                        }
                        if cleared {
                            self.mark_direct_dirty();
                        }
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.duration)
                                .speed(0.1)
                                .range(0.5..=60.0)
                                .suffix("s"),
                        )
                        .changed()
                    {
                        self.sync_clip_durations();
                        self.mark_direct_dirty();
                    }
                });
                ui.add_space(6.0);
                self.draw_timeline_track(ui);
            });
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
        painter.rect_stroke(
            track_rect,
            6.0,
            Stroke::new(1.0_f32, Color32::from_rgb(66, 74, 88)),
        );

        let time_to_x = |t: f32| {
            track_rect.left() + (t / self.duration.max(0.1)).clamp(0.0, 1.0) * track_rect.width()
        };
        let x_to_time = |x: f32| {
            ((x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0) * self.duration
        };

        if (response.clicked() || response.dragged()) && response.interact_pointer_pos().is_some() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.playing = false;
                self.current_time = x_to_time(pos.x);
                apply_character_clips(&mut self.scene, &self.clips, self.current_time);
            }
        }

        // Subtle muted keyframe ticks for OTHER characters
        for (&cid, clip) in &self.clips {
            if cid != self.active_char_id {
                for kf in &clip.keyframes {
                    let x = time_to_x(kf.time);
                    painter.line_segment(
                        [
                            Pos2::new(x, track_rect.top() + 4.0),
                            Pos2::new(x, track_rect.top() + 13.0),
                        ],
                        Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(140, 160, 190, 120)),
                    );
                }
            }
        }

        // Lip-sync ticks for active character
        if let Some(active_clip) = self.active_clip() {
            for ev in &active_clip.mouth_events {
                let x = time_to_x(ev.time);
                painter.line_segment(
                    [
                        Pos2::new(x, track_rect.bottom() - 8.0),
                        Pos2::new(x, track_rect.bottom() - 2.0),
                    ],
                    Stroke::new(2.0_f32, Color32::from_rgb(245, 132, 184)),
                );
            }

            // Keyframe diamonds for active character
            let cy = track_rect.center().y + 4.0;
            for kf in &active_clip.keyframes {
                let x = time_to_x(kf.time);
                let fill = if (kf.time - self.current_time).abs() < 0.03 {
                    Color32::from_rgb(255, 206, 68)
                } else {
                    Color32::from_rgb(92, 192, 255)
                };
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(x, cy - 7.0),
                        Pos2::new(x + 7.0, cy),
                        Pos2::new(x, cy + 7.0),
                        Pos2::new(x - 7.0, cy),
                    ],
                    fill,
                    Stroke::new(1.4_f32, Color32::from_rgb(20, 32, 48)),
                ));
            }
        }

        let px = time_to_x(self.current_time);
        painter.line_segment(
            [
                Pos2::new(px, track_rect.top()),
                Pos2::new(px, track_rect.bottom()),
            ],
            Stroke::new(2.2_f32, Color32::from_rgb(255, 98, 72)),
        );
    }
}
