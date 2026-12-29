use std::collections::{HashMap, HashSet};

use eframe::egui::{
    self, Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle,
    TextureOptions, Vec2,
};

use crate::draw_list::{
    build_scene_draw_list_with_sizes, resolve_sprite_corners, DrawCmd, DrawViewport,
};
use crate::mesh2d::{deform_mesh_world, solve_rest_fk_local};
use crate::model::{Character, ColorRgba, Scene, Vec2f};
use crate::rig::{ik_effector_world, solve_fk, WorldTransform};
use crate::skeleton206::is_detail_bone;
use crate::sprites::load_rgba_image;

fn to_color32(c: ColorRgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

fn to_pos2(p: Vec2f) -> Pos2 {
    Pos2::new(p.x, p.y)
}

fn to_stroke(s: Option<(f32, ColorRgba)>) -> Stroke {
    match s {
        Some((w, c)) => Stroke::new(w.max(0.5), to_color32(c)),
        None => Stroke::NONE,
    }
}

/// Lightweight GPU texture cache for live viewport rendering of user-imported PNG/JPG images.
#[derive(Default)]
pub struct TextureCache {
    project_dir: Option<std::path::PathBuf>,
    textures: HashMap<String, Option<TextureHandle>>,
}

impl TextureCache {
    pub fn set_project(&mut self, path: Option<&std::path::Path>) {
        self.textures.clear();
        self.project_dir = path.and_then(|p| p.parent()).map(Into::into);
    }

    pub fn resolve(&self, path: &str) -> std::path::PathBuf {
        crate::assets::resolve_asset_path(path, self.project_dir.as_deref())
    }

    pub fn get_or_load(&mut self, ctx: &egui::Context, path: &str) -> Option<&TextureHandle> {
        let key = path.trim().to_string();
        if key.is_empty() {
            return None;
        }
        if !self.textures.contains_key(&key) {
            let resolved = self.resolve(&key);
            let handle = load_rgba_image(&resolved).ok().map(|rgba| {
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color_img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture(key.clone(), color_img, TextureOptions::LINEAR)
            });
            self.textures.insert(key.clone(), handle);
        }
        self.textures.get(&key).and_then(|o| o.as_ref())
    }

    pub fn invalidate(&mut self, path: &str) {
        self.textures.remove(path.trim());
    }

    pub fn size_of(&self, path: &str) -> Option<(f32, f32)> {
        self.textures
            .get(path.trim())
            .and_then(|o| o.as_ref())
            .map(|t| {
                let s = t.size_vec2();
                (s.x, s.y)
            })
    }

    pub fn preload_mesh_sprites(&mut self, ctx: &egui::Context, scene: &Scene) {
        for sp in &scene.sprites {
            if sp.visible {
                let _ = self.get_or_load(ctx, &sp.path);
            }
        }
    }
}

pub struct ViewTransform {
    pub center: Pos2,
    pub pan: Vec2,
    pub zoom: f32,
}

impl ViewTransform {
    pub fn world_to_screen(&self, p: Vec2f) -> Pos2 {
        Pos2::new(
            self.center.x + (p.x + self.pan.x) * self.zoom,
            self.center.y + (p.y + self.pan.y) * self.zoom,
        )
    }

    pub fn screen_to_world(&self, p: Pos2) -> Vec2f {
        Vec2f::new(
            (p.x - self.center.x) / self.zoom - self.pan.x,
            (p.y - self.center.y) / self.zoom - self.pan.y,
        )
    }

    pub fn to_draw_viewport(&self, rect: Rect) -> DrawViewport {
        DrawViewport {
            width: rect.width(),
            height: rect.height(),
            center: Vec2f::new(self.center.x, self.center.y),
            pan: Vec2f::new(self.pan.x, self.pan.y),
            zoom: self.zoom,
        }
    }
}

/// Thin `egui::Painter` adapter: renders the exact canonical `Vec<DrawCmd>` produced by
/// `draw_list::build_scene_draw_list`, then overlays editor-only bones, IK handles & selection box.
#[allow(clippy::too_many_arguments)]
pub fn draw_scene(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    scene: &Scene,
    view: &ViewTransform,
    time_sec: f32,
    tex_cache: &mut TextureCache,
    active_char_id: Option<u32>,
    show_bones: bool,
    show_detail_bones: bool,
    show_ik: bool,
    selected_bone: Option<u32>,
    selected_sprite: Option<u32>,
    show_mesh_wireframe: bool,
    active_ik: Option<usize>,
    hovered_ik: Option<usize>,
) {
    let vp = view.to_draw_viewport(rect);
    tex_cache.preload_mesh_sprites(ctx, scene);
    let cmds = build_scene_draw_list_with_sizes(scene, time_sec, &vp, |p| tex_cache.size_of(p));

    for cmd in &cmds {
        render_cmd(ctx, painter, rect, tex_cache, cmd);
    }

    // Editor-only selection highlight & optional mesh wireframe for selected PNG sprite
    if let Some(sel_id) = selected_sprite {
        if let Some(sp) = scene.sprites.iter().find(|s| s.id == sel_id && s.visible) {
            if let Some(ref mesh) = sp.mesh {
                if show_mesh_wireframe {
                    let target_char_id = if mesh.bind_character_id != 0 {
                        Some(mesh.bind_character_id)
                    } else {
                        sp.character_id
                    };
                    if let Some(cid) = target_char_id {
                        if let Some(ch) = scene.character(cid) {
                            let sprite_size = tex_cache
                                .get_or_load(ctx, &sp.path)
                                .map(|t| {
                                    let s = t.size_vec2();
                                    (s.x, s.y)
                                })
                                .unwrap_or((128.0, 128.0));
                            let curr_world = solve_fk(ch);
                            let rest_fk = solve_rest_fk_local(ch);
                            let deformed =
                                deform_mesh_world(mesh, sp, sprite_size, ch, &curr_world, &rest_fk);
                            let screen_pts: Vec<Pos2> = deformed
                                .into_iter()
                                .map(|wp| view.world_to_screen(wp))
                                .collect();
                            let vcount = screen_pts.len();
                            let edge_stroke = Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(64, 224, 255, 130),
                            );
                            let dot_color = Color32::from_rgba_unmultiplied(96, 240, 255, 190);
                            let mut drawn_edges: HashSet<(u32, u32)> =
                                HashSet::with_capacity(mesh.indices.len() * 2);
                            for &[i0, i1, i2] in &mesh.indices {
                                for (a, b) in [(i0, i1), (i1, i2), (i2, i0)] {
                                    let key = (a.min(b), a.max(b));
                                    if drawn_edges.insert(key)
                                        && (a as usize) < vcount
                                        && (b as usize) < vcount
                                    {
                                        painter.line_segment(
                                            [screen_pts[a as usize], screen_pts[b as usize]],
                                            edge_stroke,
                                        );
                                    }
                                }
                            }
                            for pt in screen_pts {
                                painter.circle_filled(pt, 2.4_f32, dot_color);
                            }
                        }
                    }
                }
            } else if let Some(tex) = tex_cache.get_or_load(ctx, &sp.path) {
                let ts = tex.size_vec2();
                let mut worlds = HashMap::new();
                for ch in &scene.characters {
                    worlds.insert(ch.id, solve_fk(ch));
                }
                let parent_wt = match (sp.character_id, sp.bone_id) {
                    (Some(cid), Some(bid)) => worlds.get(&cid).and_then(|w| w.get(&bid)).copied(),
                    _ => None,
                };
                let (s, c) = sp.rotation.sin_cos();
                let hw = ts.x * 0.5 * sp.scale;
                let hh = ts.y * 0.5 * sp.scale;
                let xform = |lx: f32, ly: f32| -> Pos2 {
                    let px = if sp.flip_x { -lx } else { lx };
                    let rx = sp.offset.x + px * c - ly * s;
                    let ry = sp.offset.y + px * s + ly * c;
                    let wp = parent_wt
                        .map(|wt| wt.transform_point(Vec2f::new(rx, ry)))
                        .unwrap_or(Vec2f::new(rx, ry));
                    view.world_to_screen(wp)
                };
                painter.add(Shape::closed_line(
                    vec![
                        xform(-hw, -hh),
                        xform(hw, -hh),
                        xform(hw, hh),
                        xform(-hw, hh),
                    ],
                    Stroke::new(2.0_f32, Color32::from_rgb(255, 196, 48)),
                ));
            }
        }
    }

    // Editor-only bones & IK handle overlays on top of everything
    if let Some(active_id) = active_char_id {
        if let Some(character) = scene.characters.iter().find(|c| c.id == active_id) {
            let world = solve_fk(character);
            if show_bones {
                draw_bones(
                    painter,
                    character,
                    &world,
                    view,
                    selected_bone,
                    show_detail_bones,
                );
            }
            if show_ik {
                draw_ik_handles(painter, character, &world, view, active_ik, hovered_ik);
            }
        }
    }
}

fn render_cmd(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    tex_cache: &mut TextureCache,
    cmd: &DrawCmd,
) {
    match cmd {
        DrawCmd::VerticalGradient { top, bottom } => {
            let mut mesh = Mesh::default();
            let tc = to_color32(*top);
            let bc = to_color32(*bottom);
            mesh.colored_vertex(rect.left_top(), tc);
            mesh.colored_vertex(rect.right_top(), tc);
            mesh.colored_vertex(rect.right_bottom(), bc);
            mesh.colored_vertex(rect.left_bottom(), bc);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(mesh));
        }
        DrawCmd::BackgroundCover { path } => {
            if let Some(tex) = tex_cache.get_or_load(ctx, path) {
                let ts = tex.size_vec2();
                let src_aspect = (ts.x / ts.y.max(1.0)).max(0.01);
                let dst_aspect = (rect.width() / rect.height().max(1.0)).max(0.01);
                let uv = if src_aspect > dst_aspect {
                    let frac = dst_aspect / src_aspect;
                    let pad = (1.0 - frac) * 0.5;
                    Rect::from_min_max(Pos2::new(pad, 0.0), Pos2::new(1.0 - pad, 1.0))
                } else {
                    let frac = src_aspect / dst_aspect;
                    let pad = (1.0 - frac) * 0.5;
                    Rect::from_min_max(Pos2::new(0.0, pad), Pos2::new(1.0, 1.0 - pad))
                };
                painter.image(tex.id(), rect, uv, Color32::WHITE);
            }
        }
        DrawCmd::Rect {
            x0,
            y0,
            x1,
            y1,
            fill,
            stroke,
            radius,
        } => {
            let r = Rect::from_min_max(Pos2::new(*x0, *y0), Pos2::new(*x1, *y1));
            painter.rect(r, *radius, to_color32(*fill), to_stroke(*stroke));
        }
        DrawCmd::OrientedRoundedRect {
            center,
            width,
            height,
            radius,
            rotation,
            fill,
            stroke,
        } => {
            let pts = rounded_rect_points(*width, *height, *radius, 4);
            let (s, c) = rotation.sin_cos();
            let spts: Vec<Pos2> = pts
                .into_iter()
                .map(|p| Pos2::new(center.x + p.x * c - p.y * s, center.y + p.x * s + p.y * c))
                .collect();
            painter.add(Shape::convex_polygon(
                spts,
                to_color32(*fill),
                to_stroke(*stroke),
            ));
        }
        DrawCmd::Circle {
            center,
            radius,
            fill,
            stroke,
        } => {
            let c = to_pos2(*center);
            match (fill, stroke) {
                (Some(f), Some((sw, sc))) => {
                    painter.circle(
                        c,
                        *radius,
                        to_color32(*f),
                        Stroke::new(*sw, to_color32(*sc)),
                    );
                }
                (Some(f), None) => {
                    painter.circle_filled(c, *radius, to_color32(*f));
                }
                (None, Some((sw, sc))) => {
                    painter.circle_stroke(c, *radius, Stroke::new(*sw, to_color32(*sc)));
                }
                (None, None) => {}
            }
        }
        DrawCmd::Ellipse {
            center,
            rx,
            ry,
            fill,
        } => {
            painter.add(Shape::ellipse_filled(
                to_pos2(*center),
                Vec2::new(*rx, *ry),
                to_color32(*fill),
            ));
        }
        DrawCmd::TaperedCapsule {
            a,
            r1,
            b,
            r2,
            color,
        } => {
            let p_a = to_pos2(*a);
            let p_b = to_pos2(*b);
            let d = p_b - p_a;
            let len = d.length().max(0.001);
            let nx = -d.y / len;
            let ny = d.x / len;
            let col = to_color32(*color);
            let quad = vec![
                Pos2::new(p_a.x + nx * r1, p_a.y + ny * r1),
                Pos2::new(p_b.x + nx * r2, p_b.y + ny * r2),
                Pos2::new(p_b.x - nx * r2, p_b.y - ny * r2),
                Pos2::new(p_a.x - nx * r1, p_a.y - ny * r1),
            ];
            painter.add(Shape::convex_polygon(quad, col, Stroke::NONE));
            painter.circle_filled(p_a, *r1, col);
            painter.circle_filled(p_b, *r2, col);
        }
        DrawCmd::Polygon {
            points,
            fill,
            stroke,
        } => {
            if points.len() >= 3 {
                let spts: Vec<Pos2> = points.iter().map(|&p| to_pos2(p)).collect();
                painter.add(Shape::convex_polygon(
                    spts,
                    to_color32(*fill),
                    to_stroke(*stroke),
                ));
            }
        }
        DrawCmd::Line { a, b, width, color } => {
            let pa = to_pos2(*a);
            let pb = to_pos2(*b);
            let col = to_color32(*color);
            painter.line_segment([pa, pb], Stroke::new(*width, col));
            painter.circle_filled(pa, width * 0.5, col);
            painter.circle_filled(pb, width * 0.5, col);
        }
        DrawCmd::Ink {
            ink,
            points,
            width,
            color,
        } => {
            let mesh = preview_ink(
                *ink,
                points,
                *width,
                *color,
                painter.clip_rect(),
                painter.ctx().pixels_per_point(),
            );
            painter.add(Shape::mesh(mesh));
        }
        DrawCmd::Polyline {
            points,
            width,
            color,
        } => {
            if points.len() >= 2 {
                let spts: Vec<Pos2> = points.iter().map(|&p| to_pos2(p)).collect();
                painter.add(Shape::line(spts, Stroke::new(*width, to_color32(*color))));
            }
        }
        DrawCmd::SpriteQuad {
            path,
            corners,
            opacity,
        } => {
            if let Some(tex) = tex_cache.get_or_load(ctx, path) {
                let ts = tex.size_vec2();
                let resolved = resolve_sprite_corners(corners, ts.x, ts.y);
                let alpha = (opacity.clamp(0.0, 1.0) * 255.0) as u8;
                let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
                let mut mesh = Mesh::with_texture(tex.id());
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: to_pos2(resolved[0]),
                    uv: Pos2::new(0.0, 0.0),
                    color: tint,
                });
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: to_pos2(resolved[1]),
                    uv: Pos2::new(1.0, 0.0),
                    color: tint,
                });
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: to_pos2(resolved[2]),
                    uv: Pos2::new(1.0, 1.0),
                    color: tint,
                });
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: to_pos2(resolved[3]),
                    uv: Pos2::new(0.0, 1.0),
                    color: tint,
                });
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                painter.add(Shape::mesh(mesh));
            }
        }
        DrawCmd::TexturedMesh {
            path,
            vertices,
            indices,
            opacity,
        } => {
            if let Some(tex) = tex_cache.get_or_load(ctx, path) {
                let alpha = (opacity.clamp(0.0, 1.0) * 255.0) as u8;
                let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
                let vcount = vertices.len() as u32;
                let mut mesh = Mesh::with_texture(tex.id());
                mesh.vertices.reserve(vertices.len());
                for &(pos, uv) in vertices {
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: to_pos2(pos),
                        uv: Pos2::new(uv.x, uv.y),
                        color: tint,
                    });
                }
                for &[i0, i1, i2] in indices {
                    if i0 < vcount && i1 < vcount && i2 < vcount {
                        mesh.add_triangle(i0, i1, i2);
                    }
                }
                if !mesh.indices.is_empty() {
                    painter.add(Shape::mesh(mesh));
                }
            }
        }
        DrawCmd::SpeechBubble {
            anchor,
            text,
            tail_dir,
            font_size,
        } => {
            let font = egui::FontId::proportional(*font_size);
            let (est_w, est_h, lines) = crate::unicode_text::estimate_bubble_size(text, *font_size);
            let wrapped = lines.join("\n");
            let galley = painter.layout_no_wrap(wrapped, font, Color32::from_rgb(30, 34, 42));
            let pad = Vec2::new(16.0, 10.0);
            let bubble_size = Vec2::new(
                (galley.size().x + pad.x * 2.0).max(est_w * 0.92),
                (galley.size().y + pad.y * 2.0).max(est_h * 0.88),
            );
            let bubble_rect = Rect::from_center_size(
                Pos2::new(anchor.x, anchor.y - bubble_size.y * 0.5),
                bubble_size,
            );
            let bg = Color32::from_rgba_unmultiplied(255, 255, 255, 245);
            painter.rect(
                bubble_rect,
                12.0,
                bg,
                Stroke::new(2.0_f32, Color32::from_rgb(42, 34, 48)),
            );
            let tail = vec![
                Pos2::new(
                    bubble_rect.center().x - tail_dir * 8.0,
                    bubble_rect.bottom() - 1.0,
                ),
                Pos2::new(
                    bubble_rect.center().x - tail_dir * 18.0,
                    bubble_rect.bottom() + 12.0,
                ),
                Pos2::new(
                    bubble_rect.center().x + tail_dir * 6.0,
                    bubble_rect.bottom() - 1.0,
                ),
            ];
            painter.add(Shape::convex_polygon(tail, bg, Stroke::NONE));
            let text_pos = Pos2::new(
                bubble_rect.center().x - galley.size().x * 0.5,
                bubble_rect.center().y - galley.size().y * 0.5,
            );
            painter.galley(text_pos, galley, Color32::from_rgb(30, 34, 42));
        }
    }
}

fn rounded_rect_points(width: f32, height: f32, radius: f32, segs: usize) -> Vec<Vec2f> {
    let hw = width * 0.5;
    let hh = height * 0.5;
    let r = radius.min(hw).min(hh).max(0.0);
    let corners = [
        (hw - r, hh - r, 0.0_f32),
        (-hw + r, hh - r, std::f32::consts::FRAC_PI_2),
        (-hw + r, -hh + r, std::f32::consts::PI),
        (hw - r, -hh + r, std::f32::consts::PI * 1.5),
    ];
    let mut pts = Vec::with_capacity((segs + 1) * 4);
    for (cx, cy, start) in corners {
        for i in 0..=segs {
            let a = start + (i as f32 / segs as f32) * std::f32::consts::FRAC_PI_2;
            pts.push(Vec2f::new(cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    pts
}

/// Hit-tests the character's IK target handles (`character.ik_chains`).
pub fn hit_test_ik_handle(
    character: &Character,
    view: &ViewTransform,
    screen_pos: Pos2,
) -> Option<usize> {
    let world = solve_fk(character);
    let pick_radius = (15.0 * view.zoom).clamp(12.0, 22.0);
    let mut best: Option<(usize, f32)> = None;
    for (idx, chain) in character.ik_chains.iter().enumerate() {
        if let Some(pos_w) = ik_effector_world(chain, &world, character) {
            let dist = view.world_to_screen(pos_w).distance(screen_pos);
            if dist <= pick_radius && best.is_none_or(|(_, bd)| dist < bd) {
                best = Some((idx, dist));
            }
        }
    }
    best.map(|(i, _)| i)
}

/// Hit-tests visible bone segments (skips hidden detail bones when `show_detail_bones` is false).
pub fn hit_test_bone(
    character: &Character,
    view: &ViewTransform,
    screen_pos: Pos2,
    show_detail_bones: bool,
) -> Option<u32> {
    let world = solve_fk(character);
    let mut best: Option<(u32, f32)> = None;
    for bone in &character.bones {
        if !show_detail_bones && is_detail_bone(bone.id) {
            continue;
        }
        let Some(wt) = world.get(&bone.id) else {
            continue;
        };
        let a = view.world_to_screen(wt.transform_point(Vec2f::ZERO));
        let b = view.world_to_screen(wt.tip(bone.length.max(10.0)));
        let dist = dist_point_to_segment(screen_pos, a, b);
        let threshold = if is_detail_bone(bone.id) {
            6.5
        } else if bone.length < 22.0 {
            9.0
        } else {
            13.0
        };
        if dist <= threshold && best.is_none_or(|(_, bd)| dist < bd) {
            best = Some((bone.id, dist));
        }
    }
    best.map(|(id, _)| id)
}

fn dist_point_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn draw_bones(
    painter: &Painter,
    character: &Character,
    world: &HashMap<u32, WorldTransform>,
    view: &ViewTransform,
    selected_bone: Option<u32>,
    show_detail_bones: bool,
) {
    let eff_zoom = view.zoom * character.scale;
    // Draw anatomical detail sub-bones first (under primary bones) when toggled on.
    if show_detail_bones {
        for bone in &character.bones {
            if !is_detail_bone(bone.id) {
                continue;
            }
            let Some(wt) = world.get(&bone.id) else {
                continue;
            };
            let is_selected = selected_bone == Some(bone.id);
            let fill = if is_selected {
                Color32::from_rgba_unmultiplied(255, 196, 48, 220)
            } else {
                Color32::from_rgba_unmultiplied(120, 225, 255, 85)
            };
            let stroke_color = if is_selected {
                Color32::from_rgb(180, 72, 16)
            } else {
                Color32::from_rgba_unmultiplied(36, 128, 168, 130)
            };
            let len = bone.length.max(3.0);
            let half_w = (len * 0.14).clamp(1.0, 3.8);
            let stroke = Stroke::new(if is_selected { 1.8_f32 } else { 0.8_f32 }, stroke_color);
            let p0 = view.world_to_screen(wt.transform_point(Vec2f::ZERO));
            let p1 = view.world_to_screen(wt.transform_point(Vec2f::new(len * 0.25, -half_w)));
            let p2 = view.world_to_screen(wt.transform_point(Vec2f::new(len, 0.0)));
            let p3 = view.world_to_screen(wt.transform_point(Vec2f::new(len * 0.25, half_w)));
            painter.add(Shape::convex_polygon(vec![p0, p1, p2, p3], fill, stroke));
            painter.circle_filled(p0, (1.6 * eff_zoom).clamp(1.0, 2.8), stroke_color);
        }
    }

    for bone in &character.bones {
        if is_detail_bone(bone.id) {
            continue;
        }
        let Some(wt) = world.get(&bone.id) else {
            continue;
        };
        let is_selected = selected_bone == Some(bone.id);
        let fill = if is_selected {
            Color32::from_rgba_unmultiplied(255, 196, 48, 220)
        } else {
            Color32::from_rgba_unmultiplied(235, 245, 255, 175)
        };
        let stroke_color = if is_selected {
            Color32::from_rgb(180, 72, 16)
        } else {
            Color32::from_rgb(38, 74, 128)
        };
        let len = bone.length.max(10.0);
        let half_w = (len * 0.16).clamp(2.2, 10.0);
        let joint_r = ((len * 0.14).clamp(2.0, 6.0) * eff_zoom).clamp(2.0, 7.5);
        let stroke = Stroke::new(
            if is_selected {
                2.2_f32
            } else if len < 22.0 {
                1.0_f32
            } else {
                1.4_f32
            },
            stroke_color,
        );
        let p0 = view.world_to_screen(wt.transform_point(Vec2f::ZERO));
        let p1 = view.world_to_screen(wt.transform_point(Vec2f::new(len * 0.22, -half_w)));
        let p2 = view.world_to_screen(wt.transform_point(Vec2f::new(len, 0.0)));
        let p3 = view.world_to_screen(wt.transform_point(Vec2f::new(len * 0.22, half_w)));
        painter.add(Shape::convex_polygon(vec![p0, p1, p2, p3], fill, stroke));
        painter.circle(p0, joint_r, fill, stroke);
    }
}

fn draw_ik_handles(
    painter: &Painter,
    character: &Character,
    world: &HashMap<u32, WorldTransform>,
    view: &ViewTransform,
    active_ik: Option<usize>,
    hovered_ik: Option<usize>,
) {
    for (idx, chain) in character.ik_chains.iter().enumerate() {
        let Some(eff_world) = ik_effector_world(chain, world, character) else {
            continue;
        };
        let p = view.world_to_screen(eff_world);
        let is_active = active_ik == Some(idx);
        let is_hovered = hovered_ik == Some(idx);
        let r = if is_active {
            11.0
        } else if is_hovered {
            10.0
        } else {
            8.5
        };
        let fill = if is_active {
            Color32::from_rgba_unmultiplied(255, 112, 67, 215)
        } else if is_hovered {
            Color32::from_rgba_unmultiplied(38, 198, 174, 215)
        } else {
            Color32::from_rgba_unmultiplied(26, 188, 156, 165)
        };
        let border = if is_active {
            Color32::from_rgb(160, 44, 18)
        } else {
            Color32::from_rgb(14, 92, 78)
        };
        painter.circle(p, r, fill, Stroke::new(2.0_f32, border));
        painter.line_segment(
            [Pos2::new(p.x - 4.0, p.y), Pos2::new(p.x + 4.0, p.y)],
            Stroke::new(1.3_f32, Color32::WHITE),
        );
        painter.line_segment(
            [Pos2::new(p.x, p.y - 4.0), Pos2::new(p.x, p.y + 4.0)],
            Stroke::new(1.3_f32, Color32::WHITE),
        );
    }
}

pub(crate) fn preview_ink(
    ink: crate::ink::Ink,
    points: &[Vec2f],
    width: f32,
    color: ColorRgba,
    clip: Rect,
    scale: f32,
) -> Mesh {
    let mut mesh = Mesh::default();

    // Subdivide in physical pixels so HiDPI never changes the error tolerance.
    let local = ink.mesh(
        &points
            .iter()
            .map(|p| Vec2f::new((p.x - clip.min.x) * scale, (p.y - clip.min.y) * scale))
            .collect::<Vec<_>>(),
        width * scale,
    );
    let mut run = None;
    let mut emit = |(x, y, end, alpha): (i32, i32, i32, u8)| {
        let rect = Rect::from_min_max(
            clip.min + egui::vec2(x as f32, y as f32) / scale,
            clip.min + egui::vec2(end as f32, (y + 1) as f32) / scale,
        );
        mesh.add_colored_rect(
            rect,
            Color32::from_rgba_unmultiplied(color.r, color.g, color.b, alpha),
        );
    };
    crate::ink::coverage(
        &local,
        (clip.width() * scale).ceil() as u32,
        (clip.height() * scale).ceil() as u32,
        |x, y, c| {
            let alpha = (c * color.a as f32).round() as u8;
            if let Some((start, row, end, a)) = run {
                if row == y && end == x && a == alpha {
                    run = Some((start, row, x + 1, a));
                    return;
                }
                emit((start, row, end, a));
            }
            run = Some((x, y, x + 1, alpha));
        },
    );
    if let Some(span) = run {
        emit(span)
    }
    mesh
}
