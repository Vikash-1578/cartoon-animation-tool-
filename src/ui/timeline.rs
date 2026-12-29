use std::time::Instant;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

use crate::anim::{AnimationClip, Easing};
use crate::export::apply_character_clips;
use crate::history::EditAction;
use crate::sequence::Action;

use super::CartoonApp;

impl CartoonApp {
    pub(super) fn bottom_timeline(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("timeline_panel")
            .resizable(false)
            .exact_height(if ctx.screen_rect().width() < 1320. {
                192.
            } else {
                148.
            })
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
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
                    if ui.button("⏹ Rewind").clicked() {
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

                    ui.label("Length");
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.duration)
                                .speed(0.1)
                                .range(0.5..=60.0)
                                .suffix("s"),
                        )
                        .changed()
                    {
                        self.duration = self
                            .clips
                            .values()
                            .fold(self.duration, |d, c| d.max(c.action_end()));
                        self.sync_clip_durations();
                        self.mark_direct_dirty();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("▶ Play all").clicked() && self.has_any_animation() {
                        self.current_time = 0.;
                        self.playing = true;
                        self.last_tick = Some(Instant::now());
                        apply_character_clips(&mut self.scene, &self.clips, 0.);
                    }
                    ui.strong("Append");
                    ui.add(
                        egui::DragValue::new(&mut self.action_secs)
                            .speed(0.05)
                            .range(0.3..=30.)
                            .suffix(" s"),
                    );
                    for action in Action::ALL {
                        if ui.button(action.label()).clicked() {
                            self.edit_sequence(Edit::Append(action));
                        }
                    }
                    ui.label("Walk ΔX");
                    ui.add(
                        egui::DragValue::new(&mut self.walk_distance)
                            .range(-800.0..=800.)
                            .speed(1.),
                    );
                    ui.separator();
                    if ui
                        .button("Split at key")
                        .on_hover_text("Nearest interior key of the active block")
                        .clicked()
                    {
                        self.edit_sequence(Edit::Split);
                    }
                    ui.menu_button("Replace", |ui| {
                        for action in Action::ALL {
                            if ui.button(action.label()).clicked() {
                                self.edit_sequence(Edit::Replace(action));
                                ui.close_menu();
                            }
                        }
                    });
                    if ui.small_button("Clear motion").clicked() {
                        self.edit_sequence(Edit::Clear);
                    }
                });
                ui.add_space(4.);
                self.draw_timeline_track(ui);
            });
    }

    fn draw_timeline_track(&mut self, ui: &mut egui::Ui) {
        let desired_size = Vec2::new(ui.available_width(), 62.0);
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
            for (i, b) in active_clip.blocks.iter().enumerate() {
                let r = Rect::from_min_max(
                    Pos2::new(time_to_x(b.start), track_rect.top() + 1.),
                    Pos2::new(time_to_x(b.end) - 1., track_rect.top() + 22.),
                );
                if r.width() < 1. {
                    continue;
                }
                let color = match b.action {
                    Action::Walk => [30, 101, 160],
                    Action::Stop => [137, 81, 25],
                    Action::Talk => [15, 115, 93],
                    Action::Wave => [106, 74, 168],
                    Action::Jump => [165, 65, 112],
                };
                painter.rect_filled(r, 3., Color32::from_rgb(color[0], color[1], color[2]));
                if active_clip.block_at(self.current_time) == Some(i) {
                    painter.rect_stroke(r, 3., Stroke::new(1.5_f32, Color32::WHITE));
                }
                let label = if r.width() > 100. {
                    format!("{}  {:.2}s", b.action.label(), b.end - b.start)
                } else {
                    b.action.label().to_string()
                };
                painter.with_clip_rect(r).text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(12.),
                    Color32::WHITE,
                );
            }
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
            let cy = track_rect.center().y + 9.0;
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

enum Edit {
    Append(Action),
    Replace(Action),
    Split,
    Clear,
}
impl CartoonApp {
    fn edit_sequence(&mut self, edit: Edit) {
        let id = self.active_char_id;
        let Some(ch) = self.scene.character(id) else {
            return;
        };
        let initial = Box::new(crate::anim::Keyframe::capture(
            ch,
            self.current_time,
            Easing::Smooth,
        ));
        let before = self.clips.get(&id).cloned();
        let mut c = before
            .clone()
            .unwrap_or_else(|| AnimationClip::new("Actions", self.duration));
        c.duration = self.duration;
        c.fps = self.fps;
        let result = match edit {
            Edit::Append(a) => c.sequence(ch, a, self.action_secs, self.walk_distance, None),
            Edit::Replace(a) => c
                .block_at(self.current_time)
                .ok_or("Scrub into an action to replace it")
                .and_then(|i| c.sequence(ch, a, self.action_secs, self.walk_distance, Some(i))),
            Edit::Split => c.split_action(self.current_time),
            Edit::Clear => {
                if c.keyframes.is_empty() && c.blocks.is_empty() {
                    return;
                }
                c.keyframes.clear();
                c.blocks.clear();
                Ok(0.)
            }
        };
        let t = match result {
            Ok(t) => t,
            Err(e) => {
                self.status_msg = Some((e.into(), true));
                return;
            }
        };
        let old_duration = self.duration;
        self.duration = c.duration;
        self.clips.insert(id, c.clone());
        self.current_time = t;
        self.playing = false;
        apply_character_clips(&mut self.scene, &self.clips, t);
        self.push_history(EditAction::Sequence {
            char_id: id,
            initial,
            before: Box::new(before),
            after: Box::new(c),
            old_duration,
        });
        self.status_msg = Some((
            format!("Timeline updated at {t:.2}s · Rewind then Play for full sequence"),
            false,
        ));
    }
}

#[test]
fn timeline_history_keeps_other_actor_unchanged() {
    let mut app = CartoonApp::default();
    let other = crate::model::preset_chintu(2, crate::model::Vec2f::new(155., 30.));
    app.scene.characters.push(other);
    app.clips.insert(2, AnimationClip::new("other", 3.));
    let other_before = serde_json::to_vec(&app.clips[&2]).unwrap();
    for a in [Action::Walk, Action::Stop, Action::Talk] {
        app.edit_sequence(Edit::Append(a));
    }
    assert_eq!(app.duration, 6.);
    let saved = serde_json::to_vec(&app.clips[&1]).unwrap();
    app.perform_undo();
    assert_eq!(app.duration, 4.);
    assert_eq!(app.clips[&1].blocks.len(), 2);
    app.perform_redo();
    assert_eq!(app.duration, 6.);
    assert_eq!(saved, serde_json::to_vec(&app.clips[&1]).unwrap());
    app.edit_sequence(Edit::Clear);
    app.perform_undo();
    assert_eq!(saved, serde_json::to_vec(&app.clips[&1]).unwrap());
    assert_eq!(other_before, serde_json::to_vec(&app.clips[&2]).unwrap());
}
