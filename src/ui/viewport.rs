use std::collections::HashMap;

use eframe::egui::{self, Color32, Pos2, Sense};

use crate::history::EditAction;
use crate::model::{ColorRgba, PlaceKind, PropKind, Stroke2D, Vec2f};
use crate::renderer::{draw_scene, hit_test_bone, hit_test_ik_handle, ViewTransform};
use crate::rig::{solve_fk, solve_fk_local, solve_two_bone_ik, WorldTransform};

use super::{CartoonApp, PendingDrag, ToolMode};

impl CartoonApp {
    pub(super) fn center_viewport(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::from_rgb(28, 32, 38)))
            .show(ctx, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                let view = ViewTransform {
                    center: rect.center(),
                    pan: self.pan,
                    zoom: self.zoom,
                };
                let active_id = self.active_char_id;

                if response.dragged_by(egui::PointerButton::Middle)
                    || response.dragged_by(egui::PointerButton::Secondary)
                {
                    self.pan += response.drag_delta() / self.zoom;
                } else {
                    match self.tool_mode {
                        ToolMode::Nodes=>{},ToolMode::Draw => self.handle_draw_tool(&response, &view, active_id),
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
                if self.scene.place == PlaceKind::JungleVillage
                    || self
                        .scene
                        .props
                        .iter()
                        .any(|p| matches!(p.kind, PropKind::Chulha | PropKind::ClayPot))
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
                    self.show_detail_bones,
                    self.show_ik,
                    self.selected_bone,
                    self.selected_sprite,
                    self.show_mesh_wireframe,
                    self.active_ik_drag,
                    self.hovered_ik,
                );

                if self.tool_mode==ToolMode::Nodes && !self.playing {self.nodes(&response,&draw_view,&painter);}
let hint = match self.tool_mode {
ToolMode::Nodes=>"White anchors · Gold handles · Shift: axis lock · Alt: anchor only · Esc: cancel",
                    ToolMode::Pose => "Pose/IK: Drag green rings for IK · Drag bones to rotate · Ctrl+Z Undo · Ctrl+Y Redo",
                    ToolMode::Draw => "Draw Mode: Drag to paint freehand strokes (Ctrl+Z Undo)",
                    ToolMode::Erase => "Erase Mode: Drag over drawn strokes to erase (Ctrl+Z Undo)",
                    ToolMode::MoveSprite => "Move Sprite Mode: Drag to reposition selected PNG sprite",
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

    fn nodes(&mut self, response: &egui::Response, view: &ViewTransform, painter: &egui::Painter) {
        let origin = response.ctx.input(|i| i.pointer.press_origin());
        let mut best = 10.;
        let primary = egui::PointerButton::Primary;
        let start = response.drag_started_by(primary);
        if start {
            self.node_drag = None
        }
        let worlds: HashMap<_, _> = self
            .scene
            .characters
            .iter()
            .map(|c| (c.id, solve_fk(c)))
            .collect();
        let transform = |s: &Stroke2D| worlds.get(&s.character_id?)?.get(&s.bone_id?);
        for s in self.scene.strokes.iter().rev() {
            let wt = transform(s);
            let screen = |p| view.world_to_screen(wt.map(|t| t.transform_point(p)).unwrap_or(p));
            let degree = match s.ink.map(|ink| ink.path) {
                Some(crate::ink::Path::Quadratic) => 2,
                Some(crate::ink::Path::Cubic) => 3,
                _ => 1,
            };
            for (i, &p) in s.points.iter().enumerate() {
                let pos = screen(p);
                let control = i % degree != 0;
                if degree > 1 && i > 0 && (degree == 2 || i % degree != 2) {
                    painter.line_segment(
                        [screen(s.points[i - 1]), pos],
                        (1., Color32::from_rgb(255, 195, 48)),
                    );
                }
                painter.circle(
                    pos,
                    if control { 4. } else { 5. },
                    if control {
                        Color32::GOLD
                    } else {
                        Color32::WHITE
                    },
                    (1.5, Color32::BLACK),
                );
                if let Some(q) = origin.filter(|_| start) {
                    let d = q.distance(pos);
                    if d < best {
                        best = d;
                        self.node_drag = Some(crate::ink::NodeDrag::new(
                            s.id,
                            &s.points,
                            i,
                            degree,
                            response.ctx.input(|i| i.modifiers.alt),
                            q,
                        ));
                    }
                }
            }
        }
        if let Some(drag) = self.node_drag.take() {
            let id = drag.id;
            if let Some(s) = self.scene.strokes.iter_mut().find(|s| s.id == id) {
                let wt = transform(s);
                let stop = response.drag_stopped_by(primary);
                let cancel = response.ctx.input(|i| i.key_pressed(egui::Key::Escape))
                    || (!stop && !response.dragged_by(primary));
                let mut delta =
                    response.interact_pointer_pos().unwrap_or(drag.origin) - drag.origin;
                if response.ctx.input(|i| i.modifiers.shift) {
                    if delta.x.abs() > delta.y.abs() {
                        delta.y = 0.
                    } else {
                        delta.x = 0.
                    }
                }
                let local = |pos| {
                    let q = view.screen_to_world(pos);
                    wt.map(|t| world_to_bone_local(t, q)).unwrap_or(q)
                };
                let a = local(drag.origin);
                let b = local(drag.origin + delta);
                drag.apply(
                    &mut s.points,
                    if cancel {
                        Vec2f::ZERO
                    } else {
                        Vec2f::new(b.x - a.x, b.y - a.y)
                    },
                );
                if stop && !cancel {
                    let changes: Vec<_> = drag
                        .original
                        .iter()
                        .filter_map(|&(i, p)| {
                            s.points.get(i).filter(|&&v| v != p).map(|&v| (i, p, v))
                        })
                        .collect();
                    if !changes.is_empty() {
                        self.push_history(EditAction::MoveNode { id, changes });
                    }
                } else if !cancel {
                    self.node_drag = Some(drag);
                }
            }
        }
    }
    fn handle_draw_tool(
        &mut self,
        response: &egui::Response,
        view: &ViewTransform,
        active_id: u32,
    ) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = response
                .ctx
                .input(|i| i.pointer.press_origin())
                .or(response.interact_pointer_pos())
            {
                let wp = view.screen_to_world(pos);
                let (cid, bid, local_pt) = if self.draw_on_selected_bone {
                    if let (Some(bid), Some(ch)) =
                        (self.selected_bone, self.scene.character(active_id))
                    {
                        let world = solve_fk(ch);
                        if let Some(wt) = world.get(&bid) {
                            (Some(active_id), Some(bid), world_to_bone_local(wt, wp))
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
                    ink: Some(self.ink),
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
        }
        if response.dragged_by(egui::PointerButton::Primary)
            || response.drag_stopped_by(egui::PointerButton::Primary)
        {
            if let (Some(sid), Some(pos)) = (self.active_stroke_id, response.interact_pointer_pos())
            {
                let wp = view.screen_to_world(pos);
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
                    let degree = match stroke.ink.map(|s| s.path) {
                        Some(crate::ink::Path::Cubic) => 3,
                        Some(crate::ink::Path::Quadratic) => 2,
                        _ => 1,
                    };
                    if degree > 1 {
                        let a = stroke.points[0];
                        stroke.points.truncate(1);
                        for i in 1..=degree {
                            let t = i as f32 / degree as f32;
                            stroke
                                .points
                                .push(Vec2f::new(a.x + (pt.x - a.x) * t, a.y + (pt.y - a.y) * t));
                        }
                    } else if stroke
                        .points
                        .last()
                        .map(|p| (p.x - pt.x).powi(2) + (p.y - pt.y).powi(2) > 4.0)
                        .unwrap_or(true)
                    {
                        stroke.points.push(pt);
                    }
                }
            }
        }
        if response.drag_stopped() {
            if let Some(sid) = self.active_stroke_id.take() {
                if let Some(stroke) = self.scene.strokes.iter().find(|s| s.id == sid).cloned() {
                    self.push_history(EditAction::AddStroke { stroke });
                }
            }
        }
    }

    fn handle_erase_tool(&mut self, response: &egui::Response, view: &ViewTransform) {
        if (response.clicked_by(egui::PointerButton::Primary)
            || response.dragged_by(egui::PointerButton::Primary))
            && response.interact_pointer_pos().is_some()
        {
            let pointer_s = response.interact_pointer_pos().unwrap();
            let radius = 16.0;
            let mut worlds = HashMap::new();
            for ch in &self.scene.characters {
                worlds.insert(ch.id, solve_fk(ch));
            }
            let mut removed = Vec::new();
            let mut kept = Vec::with_capacity(self.scene.strokes.len());
            for (idx, st) in self.scene.strokes.drain(..).enumerate() {
                let bwt = match (st.character_id, st.bone_id) {
                    (Some(cid), Some(bid)) => worlds.get(&cid).and_then(|w| w.get(&bid)),
                    _ => None,
                };
                let hit = if let Some(ink) = st.ink {
                    let pts: Vec<_> = st
                        .points
                        .iter()
                        .map(|&p| {
                            let q = view
                                .world_to_screen(bwt.map(|wt| wt.transform_point(p)).unwrap_or(p));
                            crate::model::Vec2f::new(q.x, q.y)
                        })
                        .collect();
                    crate::ink::hit(
                        &ink.mesh(&pts, st.thickness * view.zoom),
                        pointer_s.to_vec2(),
                        radius,
                    )
                } else {
                    st.points.iter().any(|&p| {
                        let wp = bwt.map(|wt| wt.transform_point(p)).unwrap_or(p);
                        view.world_to_screen(wp).distance(pointer_s) <= radius
                    })
                };
                if hit {
                    removed.push((idx, st));
                } else {
                    kept.push(st);
                }
            }
            self.scene.strokes = kept;
            if !removed.is_empty() {
                self.push_history(EditAction::EraseStrokes { removed });
            }
        }
    }

    fn handle_move_sprite_tool(&mut self, response: &egui::Response, view: &ViewTransform) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(sid) = self.selected_sprite {
                if let Some(sp) = self.scene.sprites.iter().find(|s| s.id == sid) {
                    self.pending_drag = Some(PendingDrag::Sprite {
                        sprite_id: sid,
                        before_offset: sp.offset,
                    });
                }
            }
        }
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
        if response.drag_stopped() {
            if let Some(PendingDrag::Sprite {
                sprite_id,
                before_offset,
            }) = self.pending_drag.take()
            {
                if let Some(sp) = self.scene.sprites.iter().find(|s| s.id == sprite_id) {
                    if (sp.offset.x - before_offset.x).abs() > 0.1
                        || (sp.offset.y - before_offset.y).abs() > 0.1
                    {
                        self.push_history(EditAction::MoveSprite {
                            sprite_id,
                            before_offset,
                            after_offset: sp.offset,
                        });
                    }
                }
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
            if let (Some(pointer), Some(ch)) =
                (response.hover_pos(), self.scene.character(active_id))
            {
                self.hovered_ik = hit_test_ik_handle(ch, view, pointer);
            }
        }

        if response.drag_started_by(egui::PointerButton::Primary) {
            if let (Some(pointer), Some(ch)) = (
                ui.input(|i| i.pointer.press_origin()),
                self.scene.character(active_id),
            ) {
                if self.show_ik {
                    if let Some(ik_idx) = hit_test_ik_handle(ch, view, pointer) {
                        if let Some(chain) = ch.ik_chains.get(ik_idx) {
                            let ub = ch
                                .bone(chain.upper_id)
                                .map(|b| b.local.rotation)
                                .unwrap_or(0.0);
                            let lb = ch
                                .bone(chain.lower_id)
                                .map(|b| b.local.rotation)
                                .unwrap_or(0.0);
                            self.pending_drag = Some(PendingDrag::Ik {
                                char_id: active_id,
                                upper_id: chain.upper_id,
                                upper_before: ub,
                                lower_id: chain.lower_id,
                                lower_before: lb,
                            });
                            self.selected_bone = Some(chain.lower_id);
                        }
                        self.active_ik_drag = Some(ik_idx);
                        self.active_bone_drag = None;
                        self.playing = false;
                    } else if self.show_bones {
                        if let Some(bid) = hit_test_bone(ch, view, pointer, self.show_detail_bones)
                        {
                            if let Some(b) = ch.bone(bid) {
                                self.pending_drag = Some(PendingDrag::Bone {
                                    char_id: active_id,
                                    bone_id: bid,
                                    before_rot: b.local.rotation,
                                    before_pos: b.local.position,
                                });
                            }
                            self.active_bone_drag = Some(bid);
                            self.active_ik_drag = None;
                            self.selected_bone = Some(bid);
                            self.playing = false;
                        }
                    }
                } else if self.show_bones {
                    if let Some(bid) = hit_test_bone(ch, view, pointer, self.show_detail_bones) {
                        if let Some(b) = ch.bone(bid) {
                            self.pending_drag = Some(PendingDrag::Bone {
                                char_id: active_id,
                                bone_id: bid,
                                before_rot: b.local.rotation,
                                before_pos: b.local.position,
                            });
                        }
                        self.active_bone_drag = Some(bid);
                        self.active_ik_drag = None;
                        self.selected_bone = Some(bid);
                        self.playing = false;
                    }
                }
            }
        }

        if response.clicked_by(egui::PointerButton::Primary) {
            if let (Some(pointer), Some(ch)) = (
                response.interact_pointer_pos(),
                self.scene.character(active_id),
            ) {
                if self.show_ik {
                    if let Some(ik_idx) = hit_test_ik_handle(ch, view, pointer) {
                        self.selected_bone = ch.ik_chains.get(ik_idx).map(|c| c.lower_id);
                    } else if self.show_bones {
                        if let Some(bid) = hit_test_bone(ch, view, pointer, self.show_detail_bones)
                        {
                            self.selected_bone = Some(bid);
                        }
                    }
                } else if self.show_bones {
                    if let Some(bid) = hit_test_bone(ch, view, pointer, self.show_detail_bones) {
                        self.selected_bone = Some(bid);
                    }
                }
            }
        }

        let mut pose_changed = false;
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(ik_idx) = self.active_ik_drag {
                if let (Some(pointer), Some(ch)) = (
                    response.interact_pointer_pos(),
                    self.scene.character_mut(active_id),
                ) {
                    let target_world = view.screen_to_world(pointer);
                    if let Some(chain) = ch.ik_chains.get(ik_idx).cloned() {
                        if solve_two_bone_ik(ch, &chain, target_world) {
                            pose_changed = true;
                        }
                    }
                }
            } else if let Some(bone_id) = self.active_bone_drag {
                if let (Some(pointer), Some(ch)) = (
                    response.interact_pointer_pos(),
                    self.scene.character_mut(active_id),
                ) {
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
            match self.pending_drag.take() {
                Some(PendingDrag::Bone {
                    char_id,
                    bone_id,
                    before_rot,
                    before_pos,
                }) => {
                    if let Some(b) = self.scene.character(char_id).and_then(|c| c.bone(bone_id)) {
                        if (b.local.rotation - before_rot).abs() > 1e-4 {
                            self.push_history(EditAction::BonePose {
                                char_id,
                                bone_id,
                                before_rot,
                                after_rot: b.local.rotation,
                                before_pos,
                                after_pos: b.local.position,
                            });
                        }
                    }
                }
                Some(PendingDrag::Ik {
                    char_id,
                    upper_id,
                    upper_before,
                    lower_id,
                    lower_before,
                }) => {
                    if let Some(ch) = self.scene.character(char_id) {
                        let ua = ch
                            .bone(upper_id)
                            .map(|b| b.local.rotation)
                            .unwrap_or(upper_before);
                        let la = ch
                            .bone(lower_id)
                            .map(|b| b.local.rotation)
                            .unwrap_or(lower_before);
                        if (ua - upper_before).abs() > 1e-4 || (la - lower_before).abs() > 1e-4 {
                            self.push_history(EditAction::IkPose {
                                char_id,
                                upper_id,
                                upper_before,
                                upper_after: ua,
                                lower_id,
                                lower_before,
                                lower_after: la,
                            });
                        }
                    }
                }
                _ => {}
            }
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

fn world_to_bone_local(wt: &WorldTransform, p: Vec2f) -> Vec2f {
    let px = if wt.flip_x {
        2.0 * wt.origin_x - p.x
    } else {
        p.x
    };
    let dx = (px - wt.position.x) / wt.scale.x.max(0.01);
    let dy = (p.y - wt.position.y) / wt.scale.y.max(0.01);
    let (s, c) = (-wt.rotation).sin_cos();
    Vec2f::new(dx * c - dy * s, dx * s + dy * c)
}
