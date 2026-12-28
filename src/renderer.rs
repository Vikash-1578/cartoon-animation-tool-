use std::collections::HashMap;

use eframe::egui::{self, Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Vec2};

use crate::model::{
    Attachment, Character, ColorRgba, Expression, HairStyle, MouthShape, OutfitKind, PlaceKind,
    Prop, PropKind, Scene, ShapeKind, SpriteLayer, Stroke2D, Vec2f,
};
use crate::rig::{ik_effector_world, solve_fk, WorldTransform, DEFAULT_IK_CHAINS};
use crate::sprites::load_rgba_image;

/// Lightweight GPU texture cache for live viewport rendering of user-imported PNG/JPG images.
#[derive(Default)]
pub struct TextureCache {
    textures: HashMap<String, Option<TextureHandle>>,
}

impl TextureCache {
    pub fn get_or_load(&mut self, ctx: &egui::Context, path: &str) -> Option<&TextureHandle> {
        let key = path.trim().to_string();
        if key.is_empty() {
            return None;
        }
        if !self.textures.contains_key(&key) {
            let handle = load_rgba_image(std::path::Path::new(&key)).ok().map(|rgba| {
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
}

fn to_color32(c: ColorRgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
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
}

#[allow(clippy::too_many_arguments)]
pub fn draw_scene(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    scene: &Scene,
    view: &ViewTransform,
    tex_cache: &mut TextureCache,
    active_char_id: Option<u32>,
    show_bones: bool,
    show_ik: bool,
    selected_bone: Option<u32>,
    selected_sprite: Option<u32>,
    active_ik: Option<usize>,
    hovered_ik: Option<usize>,
) {
    draw_background(painter, rect, scene, view);

    // Optional user-imported custom background artwork (covers entire frame cleanly!)
    if let Some(ref bg_path) = scene.bg_image_path {
        if let Some(tex) = tex_cache.get_or_load(ctx, bg_path) {
            draw_bg_texture(painter, rect, tex);
        }
    }

    for prop in &scene.props {
        if prop.behind {
            draw_prop(painter, prop, view);
        }
    }

    let mut char_worlds: HashMap<u32, HashMap<u32, WorldTransform>> = HashMap::new();
    for ch in &scene.characters {
        char_worlds.insert(ch.id, solve_fk(ch));
    }

    if scene.show_builtin_shapes {
        for ch in &scene.characters {
            let shadow_pos =
                view.world_to_screen(Vec2f::new(ch.root_position.x, ch.root_position.y + 139.0 * ch.scale));
            let size = Vec2::new(112.0 * view.zoom * ch.scale, 18.0 * view.zoom * ch.scale);
            painter.add(Shape::ellipse_filled(
                shadow_pos,
                size * 0.5,
                Color32::from_rgba_unmultiplied(18, 42, 20, 72),
            ));
        }

        for character in &scene.characters {
            if let Some(world) = char_worlds.get(&character.id) {
                draw_character_attachments(painter, character, world, view);
                if character.show_bubble && !character.speech_text.trim().is_empty() {
                    draw_speech_bubble(painter, character, world, view);
                }
            }
        }
    }

    // User-imported PNG/JPG cutout sprites (sorted by z_order, world or bone-attached!)
    let mut sprites_sorted: Vec<&SpriteLayer> = scene.sprites.iter().filter(|s| s.visible).collect();
    sprites_sorted.sort_by_key(|s| s.z_order);
    for sprite in sprites_sorted {
        if let Some(tex) = tex_cache.get_or_load(ctx, &sprite.path) {
            draw_sprite_layer(painter, sprite, tex, &char_worlds, view, selected_sprite == Some(sprite.id));
        }
    }

    // User-drawn freehand strokes (Grease Pencil style, world or bone-attached!)
    let mut strokes_sorted: Vec<&Stroke2D> = scene.strokes.iter().collect();
    strokes_sorted.sort_by_key(|s| s.z_order);
    for stroke in strokes_sorted {
        draw_freehand_stroke(painter, stroke, &char_worlds, view);
    }

    for prop in &scene.props {
        if !prop.behind {
            draw_prop(painter, prop, view);
        }
    }

    // Draw bones & IK handles on top of everything so rigging stays clear and accessible
    for character in &scene.characters {
        if active_char_id == Some(character.id) {
            if let Some(world) = char_worlds.get(&character.id) {
                if show_bones {
                    draw_bones(painter, character, world, view, selected_bone);
                }
                if show_ik {
                    draw_ik_handles(painter, character, world, view, active_ik, hovered_ik);
                }
            }
        }
    }
}

fn draw_bg_texture(painter: &Painter, rect: Rect, tex: &TextureHandle) {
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

fn draw_sprite_layer(
    painter: &Painter,
    sprite: &SpriteLayer,
    tex: &TextureHandle,
    char_worlds: &HashMap<u32, HashMap<u32, WorldTransform>>,
    view: &ViewTransform,
    selected: bool,
) {
    let ts = tex.size_vec2();
    let hw = ts.x * 0.5 * sprite.scale;
    let hh = ts.y * 0.5 * sprite.scale;
    let (s, c) = sprite.rotation.sin_cos();

    let local_corners = [
        Vec2f::new(-hw, -hh),
        Vec2f::new(hw, -hh),
        Vec2f::new(hw, hh),
        Vec2f::new(-hw, hh),
    ];

    let xform = |p: Vec2f| -> Pos2 {
        let px = if sprite.flip_x { -p.x } else { p.x };
        let rx = sprite.offset.x + px * c - p.y * s;
        let ry = sprite.offset.y + px * s + p.y * c;
        let world_p = match (sprite.character_id, sprite.bone_id) {
            (Some(cid), Some(bid)) => char_worlds
                .get(&cid)
                .and_then(|w| w.get(&bid))
                .map(|wt| wt.transform_point(Vec2f::new(rx, ry)))
                .unwrap_or(Vec2f::new(rx, ry)),
            _ => Vec2f::new(rx, ry),
        };
        view.world_to_screen(world_p)
    };

    let p0 = xform(local_corners[0]);
    let p1 = xform(local_corners[1]);
    let p2 = xform(local_corners[2]);
    let p3 = xform(local_corners[3]);

    let alpha = (sprite.opacity.clamp(0.0, 1.0) * 255.0) as u8;
    let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);

    let mut mesh = Mesh::with_texture(tex.id());
    mesh.vertices.push(egui::epaint::Vertex { pos: p0, uv: Pos2::new(0.0, 0.0), color: tint });
    mesh.vertices.push(egui::epaint::Vertex { pos: p1, uv: Pos2::new(1.0, 0.0), color: tint });
    mesh.vertices.push(egui::epaint::Vertex { pos: p2, uv: Pos2::new(1.0, 1.0), color: tint });
    mesh.vertices.push(egui::epaint::Vertex { pos: p3, uv: Pos2::new(0.0, 1.0), color: tint });
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));

    if selected {
        painter.add(Shape::closed_line(
            vec![p0, p1, p2, p3],
            Stroke::new(2.0_f32, Color32::from_rgb(255, 196, 48)),
        ));
    }
}

fn draw_freehand_stroke(
    painter: &Painter,
    stroke: &Stroke2D,
    char_worlds: &HashMap<u32, HashMap<u32, WorldTransform>>,
    view: &ViewTransform,
) {
    if stroke.points.len() < 2 {
        return;
    }
    let bone_wt = match (stroke.character_id, stroke.bone_id) {
        (Some(cid), Some(bid)) => char_worlds.get(&cid).and_then(|w| w.get(&bid)),
        _ => None,
    };
    let screen_pts: Vec<Pos2> = stroke
        .points
        .iter()
        .map(|&p| {
            let wp = bone_wt.map(|wt| wt.transform_point(p)).unwrap_or(p);
            view.world_to_screen(wp)
        })
        .collect();
    painter.add(Shape::line(
        screen_pts,
        Stroke::new((stroke.thickness * view.zoom).max(1.0), to_color32(stroke.color)),
    ));
}

/// Hit-tests the 4 IK target handles (hands & feet) of a character.
pub fn hit_test_ik_handle(character: &Character, view: &ViewTransform, screen_pos: Pos2) -> Option<usize> {
    let world = solve_fk(character);
    let pick_radius = (15.0 * view.zoom).clamp(12.0, 22.0);

    let mut best: Option<(usize, f32)> = None;
    for (idx, chain) in DEFAULT_IK_CHAINS.iter().enumerate() {
        if let Some(pos_w) = ik_effector_world(chain, &world, character) {
            let pos_s = view.world_to_screen(pos_w);
            let dist = pos_s.distance(screen_pos);
            if dist <= pick_radius && best.map_or(true, |(_, bd)| dist < bd) {
                best = Some((idx, dist));
            }
        }
    }
    best.map(|(i, _)| i)
}

/// Hit-tests visible bone segments.
pub fn hit_test_bone(character: &Character, view: &ViewTransform, screen_pos: Pos2) -> Option<u32> {
    let world = solve_fk(character);
    let mut best: Option<(u32, f32)> = None;

    for bone in &character.bones {
        let Some(wt) = world.get(&bone.id) else {
            continue;
        };
        let a = view.world_to_screen(wt.transform_point(Vec2f::ZERO));
        let b = view.world_to_screen(wt.tip(bone.length.max(10.0)));
        let dist = dist_point_to_segment(screen_pos, a, b);
        let threshold = if bone.length < 22.0 { 9.0 } else { 13.0 };
        if dist <= threshold && best.map_or(true, |(_, bd)| dist < bd) {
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

fn draw_background(painter: &Painter, rect: Rect, scene: &Scene, view: &ViewTransform) {
    let mut mesh = Mesh::default();
    let top = to_color32(scene.sky_top);
    let bottom = to_color32(scene.sky_bottom);
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));

    let ground_y = view.world_to_screen(Vec2f::new(0.0, 183.0)).y;

    match scene.place {
        PlaceKind::SunnyPark => {
            let sun_pos = view.world_to_screen(Vec2f::new(260.0, -185.0));
            painter.circle_filled(
                sun_pos,
                50.0 * view.zoom,
                Color32::from_rgba_unmultiplied(255, 244, 150, 115),
            );
            painter.circle_filled(sun_pos, 35.0 * view.zoom, Color32::from_rgb(255, 224, 92));

            draw_cloud(painter, view.world_to_screen(Vec2f::new(-240.0, -165.0)), 1.0 * view.zoom);
            draw_cloud(painter, view.world_to_screen(Vec2f::new(70.0, -145.0)), 0.78 * view.zoom);

            let hill1 = view.world_to_screen(Vec2f::new(-190.0, 395.0));
            painter.circle_filled(hill1, 290.0 * view.zoom, to_color32(scene.hill_color));
            let hill2 = view.world_to_screen(Vec2f::new(240.0, 425.0));
            painter.circle_filled(hill2, 260.0 * view.zoom, to_color32(scene.hill_color));
        }
        PlaceKind::JungleVillage => {
            draw_cloud(painter, view.world_to_screen(Vec2f::new(-120.0, -175.0)), 0.92 * view.zoom);
            draw_cloud(painter, view.world_to_screen(Vec2f::new(190.0, -155.0)), 0.74 * view.zoom);
            let far_col = Color32::from_rgba_unmultiplied(104, 166, 128, 175);
            for (fx, fy, fr) in [
                (-380.0, 105.0, 95.0),
                (-265.0, 90.0, 108.0),
                (-145.0, 110.0, 88.0),
                (-30.0, 95.0, 102.0),
                (90.0, 112.0, 90.0),
                (210.0, 92.0, 106.0),
                (340.0, 108.0, 96.0),
            ] {
                painter.circle_filled(view.world_to_screen(Vec2f::new(fx, fy)), fr * view.zoom, far_col);
            }
            painter.circle_filled(view.world_to_screen(Vec2f::new(-220.0, 390.0)), 290.0 * view.zoom, to_color32(scene.hill_color));
            painter.circle_filled(view.world_to_screen(Vec2f::new(260.0, 410.0)), 280.0 * view.zoom, to_color32(scene.hill_color));
            for (ox, spread) in [(-280.0_f32, 70.0), (-90.0, 58.0), (140.0, 66.0)] {
                let ray = vec![
                    view.world_to_screen(Vec2f::new(ox, -280.0)),
                    view.world_to_screen(Vec2f::new(ox + spread, -280.0)),
                    view.world_to_screen(Vec2f::new(ox + spread + 170.0, 210.0)),
                    view.world_to_screen(Vec2f::new(ox + 120.0, 210.0)),
                ];
                painter.add(Shape::convex_polygon(ray, Color32::from_rgba_unmultiplied(255, 248, 198, 28), Stroke::NONE));
            }
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(rect.left(), ground_y - 10.0 * view.zoom), Pos2::new(rect.right(), ground_y + 2.0 * view.zoom)),
                0.0,
                Color32::from_rgb(86, 158, 66),
            );
        }
        PlaceKind::SunsetCity => {
            let sun_pos = view.world_to_screen(Vec2f::new(0.0, 120.0));
            painter.circle_filled(
                sun_pos,
                90.0 * view.zoom,
                Color32::from_rgba_unmultiplied(255, 200, 110, 95),
            );
            painter.circle_filled(sun_pos, 62.0 * view.zoom, Color32::from_rgb(255, 198, 92));

            let buildings = [
                (-380.0, 95.0, 210.0),
                (-270.0, 80.0, 260.0),
                (-175.0, 100.0, 180.0),
                (-60.0, 110.0, 290.0),
                (65.0, 85.0, 220.0),
                (165.0, 105.0, 275.0),
                (285.0, 95.0, 195.0),
            ];
            let bcol = to_color32(scene.hill_color);
            let win_col = Color32::from_rgba_unmultiplied(255, 232, 138, 190);
            for (bx, bw, bh) in buildings {
                let p0 = view.world_to_screen(Vec2f::new(bx, 183.0 - bh));
                let p1 = view.world_to_screen(Vec2f::new(bx + bw, 183.0));
                painter.rect_filled(Rect::from_min_max(p0, p1), 0.0, bcol);
                let mut wy = 183.0 - bh + 22.0;
                while wy < 160.0 {
                    let mut wx = bx + 14.0;
                    while wx < bx + bw - 22.0 {
                        let w0 = view.world_to_screen(Vec2f::new(wx, wy));
                        let w1 = view.world_to_screen(Vec2f::new(wx + 12.0, wy + 16.0));
                        painter.rect_filled(Rect::from_min_max(w0, w1), 0.0, win_col);
                        wx += 24.0;
                    }
                    wy += 28.0;
                }
            }
        }
        PlaceKind::NightForest => {
            let stars = [
                (-350.0, -210.0), (-260.0, -150.0), (-180.0, -225.0), (-90.0, -170.0),
                (-20.0, -215.0), (50.0, -180.0), (140.0, -220.0), (220.0, -160.0),
                (310.0, -205.0), (360.0, -135.0), (-310.0, -105.0), (190.0, -110.0),
            ];
            for (i, (sx, sy)) in stars.into_iter().enumerate() {
                let p = view.world_to_screen(Vec2f::new(sx, sy));
                let r = if i % 3 == 0 { 2.8 } else { 1.9 } * view.zoom;
                painter.circle_filled(p, r, Color32::from_rgb(255, 250, 210));
            }
            let moon = view.world_to_screen(Vec2f::new(260.0, -175.0));
            painter.circle_filled(moon, 42.0 * view.zoom, Color32::from_rgba_unmultiplied(220, 236, 255, 70));
            painter.circle_filled(moon, 28.0 * view.zoom, Color32::from_rgb(245, 242, 210));

            let pine = to_color32(scene.hill_color);
            for tx in [-340.0, -240.0, -130.0, -20.0, 90.0, 210.0, 320.0] {
                let pts = vec![
                    view.world_to_screen(Vec2f::new(tx, -30.0)),
                    view.world_to_screen(Vec2f::new(tx - 58.0, 183.0)),
                    view.world_to_screen(Vec2f::new(tx + 58.0, 183.0)),
                ];
                painter.add(Shape::convex_polygon(pts, pine, Stroke::NONE));
            }
        }
        PlaceKind::Classroom => {
            let b0 = view.world_to_screen(Vec2f::new(-220.0, -130.0));
            let b1 = view.world_to_screen(Vec2f::new(220.0, 45.0));
            let board = Rect::from_min_max(b0, b1);
            painter.rect_filled(board.expand(10.0 * view.zoom), 4.0, Color32::from_rgb(132, 86, 48));
            painter.rect_filled(board, 2.0, Color32::from_rgb(42, 92, 64));

            let w0 = view.world_to_screen(Vec2f::new(-900.0, 160.0));
            let w1 = view.world_to_screen(Vec2f::new(900.0, 183.0));
            painter.rect_filled(Rect::from_min_max(w0, w1), 0.0, to_color32(scene.hill_color));
        }
        PlaceKind::Studio => {
            let c = view.world_to_screen(Vec2f::new(0.0, 40.0));
            painter.add(Shape::ellipse_filled(
                c,
                Vec2::new(420.0 * view.zoom, 220.0 * view.zoom),
                Color32::from_rgba_unmultiplied(255, 255, 255, 90),
            ));
        }
    }

    let ground_rect = Rect::from_min_max(
        Pos2::new(rect.left(), ground_y),
        Pos2::new(rect.right(), rect.bottom()),
    );
    painter.rect_filled(ground_rect, 0.0, to_color32(scene.ground_color));
    let edge = Color32::from_rgb(
        scene.ground_color.r.saturating_sub(22),
        scene.ground_color.g.saturating_sub(22),
        scene.ground_color.b.saturating_sub(22),
    );
    painter.line_segment(
        [Pos2::new(rect.left(), ground_y), Pos2::new(rect.right(), ground_y)],
        Stroke::new(2.0_f32, edge),
    );
}

fn draw_cloud(painter: &Painter, center: Pos2, s: f32) {
    let c = Color32::from_rgba_unmultiplied(255, 255, 255, 235);
    painter.circle_filled(center, 26.0 * s, c);
    painter.circle_filled(center + Vec2::new(-24.0 * s, 8.0 * s), 20.0 * s, c);
    painter.circle_filled(center + Vec2::new(24.0 * s, 8.0 * s), 22.0 * s, c);
    painter.rect_filled(
        Rect::from_center_size(center + Vec2::new(0.0, 16.0 * s), Vec2::new(56.0 * s, 22.0 * s)),
        8.0 * s,
        c,
    );
}

fn draw_prop(painter: &Painter, prop: &Prop, view: &ViewTransform) {
    let p = view.world_to_screen(prop.position);
    let s = prop.scale * view.zoom;
    let col = to_color32(prop.color);
    let outline = Color32::from_rgb(42, 34, 48);

    match prop.kind {
        PropKind::Tree => {
            let trunk = Rect::from_center_size(
                Pos2::new(p.x, p.y - 55.0 * s),
                Vec2::new(22.0 * s, 110.0 * s),
            );
            painter.rect(trunk, 6.0 * s, Color32::from_rgb(128, 86, 52), Stroke::new((2.0 * s).max(1.0), outline));
            painter.circle_filled(Pos2::new(p.x, p.y - 125.0 * s), 52.0 * s, col);
            painter.circle_filled(Pos2::new(p.x - 38.0 * s, p.y - 102.0 * s), 36.0 * s, col);
            painter.circle_filled(Pos2::new(p.x + 38.0 * s, p.y - 102.0 * s), 36.0 * s, col);
            painter.circle_filled(
                Pos2::new(p.x - 12.0 * s, p.y - 140.0 * s),
                22.0 * s,
                Color32::from_rgba_unmultiplied(255, 255, 255, 42),
            );
        }
        PropKind::Bush => {
            painter.circle_filled(Pos2::new(p.x - 28.0 * s, p.y - 16.0 * s), 22.0 * s, col);
            painter.circle_filled(Pos2::new(p.x, p.y - 24.0 * s), 28.0 * s, col);
            painter.circle_filled(Pos2::new(p.x + 28.0 * s, p.y - 16.0 * s), 22.0 * s, col);
            painter.circle_filled(Pos2::new(p.x - 14.0 * s, p.y - 22.0 * s), 5.0 * s, Color32::from_rgb(255, 112, 148));
            painter.circle_filled(Pos2::new(p.x + 18.0 * s, p.y - 18.0 * s), 5.0 * s, Color32::from_rgb(255, 212, 82));
        }
        PropKind::House => {
            let body = Rect::from_min_max(
                Pos2::new(p.x - 65.0 * s, p.y - 95.0 * s),
                Pos2::new(p.x + 65.0 * s, p.y),
            );
            painter.rect(body, 2.0, Color32::from_rgb(245, 228, 198), Stroke::new((1.8 * s).max(1.0), outline));
            let roof = vec![
                Pos2::new(p.x - 80.0 * s, p.y - 92.0 * s),
                Pos2::new(p.x, p.y - 158.0 * s),
                Pos2::new(p.x + 80.0 * s, p.y - 92.0 * s),
            ];
            painter.add(Shape::convex_polygon(roof, col, Stroke::new((1.8 * s).max(1.0), outline)));
            let door = Rect::from_min_max(Pos2::new(p.x - 16.0 * s, p.y - 48.0 * s), Pos2::new(p.x + 16.0 * s, p.y));
            painter.rect_filled(door, 3.0, Color32::from_rgb(128, 78, 48));
            for wx in [-50.0, 24.0] {
                let win = Rect::from_min_max(
                    Pos2::new(p.x + wx * s, p.y - 72.0 * s),
                    Pos2::new(p.x + (wx + 26.0) * s, p.y - 46.0 * s),
                );
                painter.rect(win, 2.0, Color32::from_rgb(154, 212, 248), Stroke::new(1.5_f32, outline));
            }
        }
        PropKind::Hut => {
            let body = Rect::from_center_size(Pos2::new(p.x, p.y - 52.0 * s), Vec2::new(124.0 * s, 102.0 * s));
            painter.rect(body, 5.0 * s, Color32::from_rgb(206, 174, 124), Stroke::new((1.8 * s).max(1.0), outline));
            painter.rect_filled(Rect::from_center_size(Pos2::new(p.x, p.y - 32.0 * s), Vec2::new(36.0 * s, 64.0 * s)), 12.0 * s, Color32::from_rgb(78, 52, 34));
            let roof = vec![Pos2::new(p.x - 84.0 * s, p.y - 93.0 * s), Pos2::new(p.x, p.y - 166.0 * s), Pos2::new(p.x + 84.0 * s, p.y - 93.0 * s)];
            painter.add(Shape::convex_polygon(roof, col, Stroke::new((2.0 * s).max(1.0), outline)));
        }
        PropKind::Chulha => {
            let stove = Rect::from_center_size(Pos2::new(p.x, p.y - 28.0 * s), Vec2::new(112.0 * s, 52.0 * s));
            painter.rect(stove, 7.0 * s, col, Stroke::new((1.8 * s).max(1.0), outline));
            painter.rect_filled(Rect::from_center_size(Pos2::new(p.x, p.y - 16.0 * s), Vec2::new(46.0 * s, 30.0 * s)), 10.0 * s, Color32::from_rgb(52, 32, 24));
            painter.circle_filled(Pos2::new(p.x, p.y - 12.0 * s), 12.0 * s, Color32::from_rgb(255, 136, 36));
            painter.circle_filled(Pos2::new(p.x, p.y - 10.0 * s), 6.5 * s, Color32::from_rgb(255, 232, 92));
            painter.add(Shape::ellipse_filled(Pos2::new(p.x, p.y - 68.0 * s), Vec2::new(36.0 * s, 24.0 * s), Color32::from_rgb(172, 86, 46)));
            for i in 0..3 {
                let r = (10.0 + i as f32 * 5.0) * s;
                painter.circle_filled(Pos2::new(p.x + (i as f32 - 1.0) * 6.0 * s, p.y - (104.0 + i as f32 * 22.0) * s), r, Color32::from_rgba_unmultiplied(255, 255, 255, 110 - i as u8 * 28));
            }
        }
        PropKind::ClayPot => {
            painter.add(Shape::ellipse_filled(Pos2::new(p.x, p.y - 24.0 * s), Vec2::new(34.0 * s, 24.0 * s), col));
            painter.rect_filled(Rect::from_center_size(Pos2::new(p.x, p.y - 44.0 * s), Vec2::new(44.0 * s, 10.0 * s)), 4.0 * s, outline);
        }
        PropKind::Signboard => {
            for px in [-52.0, 52.0] {
                painter.rect(Rect::from_center_size(Pos2::new(p.x + px * s, p.y - 105.0 * s), Vec2::new(8.0 * s, 208.0 * s)), 3.0, Color32::from_rgb(176, 142, 76), Stroke::new(1.5_f32, outline));
            }
            painter.rect(Rect::from_center_size(Pos2::new(p.x, p.y - 165.0 * s), Vec2::new(158.0 * s, 54.0 * s)), 6.0 * s, col, Stroke::new((1.8 * s).max(1.0), outline));
        }
        PropKind::Balloon => {
            painter.line_segment([p, Pos2::new(p.x, p.y - 72.0 * s)], Stroke::new((1.6 * s).max(1.0), outline));
            painter.add(Shape::ellipse_filled(
                Pos2::new(p.x, p.y - 96.0 * s),
                Vec2::new(22.0 * s, 27.0 * s),
                col,
            ));
            painter.circle_filled(
                Pos2::new(p.x - 7.0 * s, p.y - 106.0 * s),
                6.0 * s,
                Color32::from_rgba_unmultiplied(255, 255, 255, 110),
            );
        }
        PropKind::Bench => {
            let seat = Rect::from_min_max(Pos2::new(p.x - 54.0 * s, p.y - 28.0 * s), Pos2::new(p.x + 54.0 * s, p.y - 20.0 * s));
            let back = Rect::from_min_max(Pos2::new(p.x - 54.0 * s, p.y - 50.0 * s), Pos2::new(p.x + 54.0 * s, p.y - 40.0 * s));
            painter.rect_filled(seat, 2.0, col);
            painter.rect_filled(back, 2.0, col);
            for lx in [-40.0, 38.0] {
                let leg = Rect::from_min_max(Pos2::new(p.x + (lx - 2.0) * s, p.y - 48.0 * s), Pos2::new(p.x + (lx + 4.0) * s, p.y));
                painter.rect_filled(leg, 0.0, outline);
            }
        }
        PropKind::LampPost => {
            let pole = Rect::from_min_max(Pos2::new(p.x - 4.0 * s, p.y - 155.0 * s), Pos2::new(p.x + 4.0 * s, p.y));
            painter.rect_filled(pole, 0.0, Color32::from_rgb(52, 56, 66));
            painter.circle_filled(Pos2::new(p.x, p.y - 160.0 * s), 24.0 * s, Color32::from_rgba_unmultiplied(255, 232, 140, 80));
            painter.circle_filled(Pos2::new(p.x, p.y - 160.0 * s), 12.0 * s, Color32::from_rgb(255, 242, 168));
        }
    }
}

fn draw_speech_bubble(
    painter: &Painter,
    character: &Character,
    world: &std::collections::HashMap<u32, WorldTransform>,
    view: &ViewTransform,
) {
    let Some(head_wt) = world.get(&3) else {
        return;
    };
    let head_top = view.world_to_screen(head_wt.transform_point(Vec2f::new(105.0, 0.0)));
    let dir = if character.flip_x { -1.0 } else { 1.0 };
    let anchor = Pos2::new(head_top.x + dir * 24.0 * view.zoom, head_top.y - 26.0 * view.zoom);

    let font = egui::FontId::proportional((14.0 * view.zoom).clamp(11.0, 22.0));
    let galley = painter.layout_no_wrap(character.speech_text.clone(), font, Color32::from_rgb(30, 34, 42));
    let pad = Vec2::new(14.0, 9.0);
    let bubble_size = galley.size() + pad * 2.0;
    let bubble_rect = Rect::from_center_size(
        Pos2::new(anchor.x, anchor.y - bubble_size.y * 0.5),
        bubble_size,
    );

    let stroke = Stroke::new(2.0_f32, Color32::from_rgb(42, 34, 48));
    painter.rect(bubble_rect, 12.0, Color32::from_rgba_unmultiplied(255, 255, 255, 245), stroke);

    // Tail triangle
    let tail = vec![
        Pos2::new(bubble_rect.center().x - dir * 8.0, bubble_rect.bottom() - 1.0),
        Pos2::new(bubble_rect.center().x - dir * 18.0, bubble_rect.bottom() + 12.0),
        Pos2::new(bubble_rect.center().x + dir * 6.0, bubble_rect.bottom() - 1.0),
    ];
    painter.add(Shape::convex_polygon(tail, Color32::from_rgba_unmultiplied(255, 255, 255, 245), Stroke::NONE));

    painter.galley(bubble_rect.min + pad, galley, Color32::from_rgb(30, 34, 42));
}

fn darken(c: ColorRgba, amt: f32) -> Color32 {
    let k = (1.0 - amt).clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (c.r as f32 * k) as u8,
        (c.g as f32 * k) as u8,
        (c.b as f32 * k) as u8,
        c.a,
    )
}

fn lighten(c: ColorRgba, amt: f32) -> Color32 {
    let k = amt.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (c.r as f32 + (255.0 - c.r as f32) * k) as u8,
        (c.g as f32 + (255.0 - c.g as f32) * k) as u8,
        (c.b as f32 + (255.0 - c.b as f32) * k) as u8,
        c.a,
    )
}

fn soft_ink(c: ColorRgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r.saturating_add(16), c.g.saturating_add(10), c.b.saturating_add(10), c.a)
}

fn limb_radii(bone_id: u32, width: f32) -> (f32, f32) {
    match bone_id {
        4 | 6 => (width * 0.56, width * 0.46),
        5 | 7 => (width * 0.55, width * 0.43),
        8 | 10 => (width * 0.56, width * 0.44),
        9 | 11 => (width * 0.53, width * 0.40),
        13..=17 | 19..=23 => (width * 0.52, width * 0.40),
        _ => (width * 0.5, width * 0.5),
    }
}

fn draw_tapered_capsule_egui(
    painter: &Painter,
    wt: WorldTransform,
    offset: Vec2f,
    bone_len: f32,
    r1: f32,
    r2: f32,
    color: Color32,
    view: &ViewTransform,
    eff_zoom: f32,
) {
    let p_a = view.world_to_screen(wt.transform_point(offset));
    let p_b = view.world_to_screen(wt.transform_point(Vec2f::new(offset.x + bone_len, offset.y)));
    let ra = r1 * eff_zoom;
    let rb = r2 * eff_zoom;

    let d = p_b - p_a;
    let len = d.length().max(0.001);
    let nx = -d.y / len;
    let ny = d.x / len;

    let quad = vec![
        Pos2::new(p_a.x + nx * ra, p_a.y + ny * ra),
        Pos2::new(p_b.x + nx * rb, p_b.y + ny * rb),
        Pos2::new(p_b.x - nx * rb, p_b.y - ny * rb),
        Pos2::new(p_a.x - nx * ra, p_a.y - ny * ra),
    ];
    painter.add(Shape::convex_polygon(quad, color, Stroke::NONE));
    painter.circle_filled(p_a, ra, color);
    painter.circle_filled(p_b, rb, color);
}

fn draw_character_attachments(
    painter: &Painter,
    character: &Character,
    world: &std::collections::HashMap<u32, WorldTransform>,
    view: &ViewTransform,
) {
    let eff_zoom = view.zoom * character.scale;

    // Smooth rounded pelvis cap uniting hip & thighs seamlessly under the shirt.
    if let Some(hip_wt) = world.get(&1) {
        let pants = to_color32(character.sample_color("pants"));
        let ink = soft_ink(ColorRgba::rgb(42, 34, 48));
        let base_stroke = (2.2 * eff_zoom).max(1.1);
        let pts_out = rounded_rect_points(
            Vec2f::new(4.0, 0.0),
            24.0 + base_stroke * 1.9 / eff_zoom,
            60.0 + base_stroke * 1.9 / eff_zoom,
            13.0,
            4,
        );
        let spts_out: Vec<Pos2> = pts_out.into_iter().map(|p| view.world_to_screen(hip_wt.transform_point(p))).collect();
        painter.add(Shape::convex_polygon(spts_out, ink, Stroke::NONE));

        let pts = rounded_rect_points(Vec2f::new(4.0, 0.0), 24.0, 60.0, 11.0, 4);
        let spts: Vec<Pos2> = pts.into_iter().map(|p| view.world_to_screen(hip_wt.transform_point(p))).collect();
        painter.add(Shape::convex_polygon(spts, pants, Stroke::NONE));
    }

    #[derive(Clone, Copy)]
    struct DrawItem<'a> {
        bone_id: u32,
        att: &'a Attachment,
        bone_len: f32,
        wt: WorldTransform,
    }

    let limb_group = |bone_id: u32, kind: &ShapeKind| -> Option<(u8, i32, u8)> {
        match (bone_id, kind) {
            (5, ShapeKind::Capsule { .. }) => Some((0, 0, 0)),
            (12, ShapeKind::RoundedRect { .. }) => Some((0, 0, 1)),
            (4, ShapeKind::Capsule { .. }) => Some((0, 0, 2)),
            (7, ShapeKind::Capsule { .. }) => Some((1, 4, 0)),
            (18, ShapeKind::RoundedRect { .. }) => Some((1, 4, 1)),
            (6, ShapeKind::Capsule { .. }) => Some((1, 4, 2)),
            (8, ShapeKind::Capsule { .. }) => Some((2, 1, 0)),
            (9, ShapeKind::Capsule { .. }) => Some((2, 1, 1)),
            (10, ShapeKind::Capsule { .. }) => Some((3, 1, 0)),
            (11, ShapeKind::Capsule { .. }) => Some((3, 1, 1)),
            _ => None,
        }
    };

    enum RenderEntry<'a> {
        Single(DrawItem<'a>),
        LimbGroup(Vec<(u8, DrawItem<'a>)>),
    }

    let mut groups: [Vec<(u8, DrawItem<'_>)>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut group_z = [0_i32, 4, 1, 1];
    let mut entries: Vec<(i32, u8, RenderEntry<'_>)> = Vec::new();

    for bone in &character.bones {
        if let Some(wt) = world.get(&bone.id) {
            for att in &bone.attachments {
                let item = DrawItem {
                    bone_id: bone.id,
                    att,
                    bone_len: bone.length,
                    wt: *wt,
                };
                if let Some((gid, gz, priority)) = limb_group(bone.id, &att.kind) {
                    group_z[gid as usize] = gz;
                    groups[gid as usize].push((priority, item));
                } else {
                    let sub_order = if matches!(item.bone_id, 9 | 11) { 2 } else { 1 };
                    entries.push((att.z_order, sub_order, RenderEntry::Single(item)));
                }
            }
        }
    }

    for (gid, grp) in groups.into_iter().enumerate() {
        if !grp.is_empty() {
            entries.push((group_z[gid], 0, RenderEntry::LimbGroup(grp)));
        }
    }

    entries.sort_by_key(|(z, sub, _)| (*z, *sub));

    for (_, _, entry) in entries {
        match entry {
            RenderEntry::Single(item) => {
                if item.att.name == "Shirt" {
                    draw_smooth_torso_egui(
                        painter,
                        item.wt,
                        item.att.fill,
                        soft_ink(item.att.stroke),
                        character.outfit,
                        view,
                        eff_zoom,
                    );
                } else if item.att.name.starts_with("Shoe") {
                    draw_shoe_egui(painter, item.wt, item.att.offset, item.att.fill, soft_ink(item.att.stroke), view, eff_zoom);
                } else {
                    draw_single_attachment(painter, item.bone_id, item.att, item.bone_len, item.wt, character, view, eff_zoom);
                }
            }
            RenderEntry::LimbGroup(mut items) => {
                items.sort_by_key(|(prio, _)| *prio);
                for (_, item) in &items {
                    draw_attachment_outline(painter, item.bone_id, item.att, item.bone_len, item.wt, view, eff_zoom);
                }
                for (_, item) in &items {
                    draw_attachment_fill(painter, item.bone_id, item.att, item.bone_len, item.wt, view, eff_zoom);
                }
            }
        }
    }
}

fn draw_smooth_torso_egui(
    painter: &Painter,
    wt: WorldTransform,
    fill: ColorRgba,
    ink: Color32,
    outfit: OutfitKind,
    view: &ViewTransform,
    eff_zoom: f32,
) {
    let base_stroke = (2.3 * eff_zoom).max(1.1);
    let b = Vec2f::new(26.0, 0.0);
    let len = 40.0;
    let r_bot = 36.0;
    let r_top = 34.0;
    let br = base_stroke / eff_zoom;

    draw_tapered_capsule_egui(painter, wt, b, len, r_bot + br, r_top + br, ink, view, eff_zoom);
    draw_tapered_capsule_egui(painter, wt, b, len, r_bot, r_top, to_color32(fill), view, eff_zoom);
    draw_tapered_capsule_egui(
        painter,
        wt,
        Vec2f::new(24.0, 9.0),
        38.0,
        r_bot * 0.66,
        r_top * 0.62,
        darken(fill, 0.14),
        view,
        eff_zoom,
    );
    draw_tapered_capsule_egui(
        painter,
        wt,
        Vec2f::new(29.0, -4.0),
        39.0,
        r_bot * 0.78,
        r_top * 0.78,
        to_color32(fill),
        view,
        eff_zoom,
    );
    match outfit {
        OutfitKind::Casual => {}
        OutfitKind::KurtaDhoti => {
            let pts = rounded_rect_points(Vec2f::new(6.0, 0.0), 20.0, 70.0, 8.0, 3);
            let spts: Vec<Pos2> = pts.into_iter().map(|p| view.world_to_screen(wt.transform_point(p))).collect();
            painter.add(Shape::convex_polygon(spts, to_color32(fill), Stroke::new(base_stroke * 0.9, ink)));
        }
        OutfitKind::Saree => {
            let pts = rounded_rect_points(Vec2f::new(6.0, 0.0), 20.0, 70.0, 7.0, 3);
            let spts: Vec<Pos2> = pts.into_iter().map(|p| view.world_to_screen(wt.transform_point(p))).collect();
            painter.add(Shape::convex_polygon(spts, to_color32(fill), Stroke::new(base_stroke * 0.9, ink)));
            let p0 = view.world_to_screen(wt.transform_point(Vec2f::new(82.0, -20.0)));
            let p1 = view.world_to_screen(wt.transform_point(Vec2f::new(20.0, 26.0)));
            painter.line_segment([p0, p1], Stroke::new(24.0 * eff_zoom, Color32::from_rgb(252, 206, 76)));
            painter.line_segment([p0, p1], Stroke::new(17.0 * eff_zoom, darken(fill, 0.08)));
        }
        OutfitKind::ElderShawl => {
            let p0 = view.world_to_screen(wt.transform_point(Vec2f::new(82.0, -22.0)));
            let p1 = view.world_to_screen(wt.transform_point(Vec2f::new(18.0, 22.0)));
            painter.line_segment([p0, p1], Stroke::new(22.0 * eff_zoom, Color32::from_rgb(172, 118, 178)));
            painter.line_segment([p0, p1], Stroke::new(5.0 * eff_zoom, Color32::from_rgba_unmultiplied(255, 232, 168, 180)));
        }
    }
    let h = view.world_to_screen(wt.transform_point(Vec2f::new(68.0, -14.0)));
    painter.add(Shape::ellipse_filled(
        h,
        Vec2::new(11.0 * eff_zoom, 7.0 * eff_zoom),
        Color32::from_rgba_unmultiplied(255, 255, 255, 38),
    ));
    let c = view.world_to_screen(wt.transform_point(Vec2f::new(94.0, 0.0)));
    painter.add(Shape::ellipse_filled(c, Vec2::new(17.0 * eff_zoom, 8.0 * eff_zoom), lighten(fill, 0.55)));
}

fn draw_shoe_egui(
    painter: &Painter,
    wt: WorldTransform,
    offset: Vec2f,
    fill: ColorRgba,
    ink: Color32,
    view: &ViewTransform,
    eff_zoom: f32,
) {
    let base_stroke = (2.1 * eff_zoom).max(1.0);
    let br = base_stroke * 1.9 / eff_zoom;
    let pts_out = rounded_rect_points(offset, 19.0 + br, 38.0 + br, 9.5 + br * 0.5, 4);
    let spts_out: Vec<Pos2> = pts_out.into_iter().map(|p| view.world_to_screen(wt.transform_point(p))).collect();
    painter.add(Shape::convex_polygon(spts_out, ink, Stroke::NONE));

    let pts = rounded_rect_points(offset, 19.0, 38.0, 9.0, 4);
    let spts: Vec<Pos2> = pts.into_iter().map(|p| view.world_to_screen(wt.transform_point(p))).collect();
    painter.add(Shape::convex_polygon(spts, to_color32(fill), Stroke::NONE));

    let sole = rounded_rect_points(Vec2f::new(offset.x + 6.5, offset.y), 5.2, 35.0, 2.6, 3);
    let ssole: Vec<Pos2> = sole.into_iter().map(|p| view.world_to_screen(wt.transform_point(p))).collect();
    painter.add(Shape::convex_polygon(ssole, Color32::from_rgb(248, 248, 250), Stroke::NONE));

    let h = view.world_to_screen(wt.transform_point(Vec2f::new(offset.x - 3.5, offset.y + 8.0)));
    painter.circle_filled(h, 3.6 * eff_zoom, Color32::from_rgba_unmultiplied(255, 255, 255, 115));
}

#[allow(clippy::too_many_arguments)]
fn draw_single_attachment(
    painter: &Painter,
    bone_id: u32,
    att: &Attachment,
    bone_len: f32,
    wt: WorldTransform,
    character: &Character,
    view: &ViewTransform,
    eff_zoom: f32,
) {
    let fill = to_color32(att.fill);
    let stroke = Stroke::new((2.3 * eff_zoom).max(1.0), soft_ink(att.stroke));

    match &att.kind {
        ShapeKind::Capsule { .. } | ShapeKind::RoundedRect { .. } => {
            draw_attachment_outline(painter, bone_id, att, bone_len, wt, view, eff_zoom);
            draw_attachment_fill(painter, bone_id, att, bone_len, wt, view, eff_zoom);
        }
        ShapeKind::Circle { radius } => {
            let c = view.world_to_screen(wt.transform_point(att.offset));
            painter.circle(c, radius * eff_zoom, fill, stroke);
        }
        ShapeKind::Head { radius } => {
            draw_cartoon_head(painter, wt, att.offset, *radius, att.fill, stroke, character, view, eff_zoom);
        }
    }
}

fn draw_attachment_outline(
    painter: &Painter,
    bone_id: u32,
    att: &Attachment,
    bone_len: f32,
    wt: WorldTransform,
    view: &ViewTransform,
    eff_zoom: f32,
) {
    let base_stroke = (2.3 * eff_zoom).max(1.0);
    let outline_color = soft_ink(att.stroke);

    match &att.kind {
        ShapeKind::Capsule { width } => {
            let (r1, r2) = limb_radii(bone_id, *width);
            let border = (base_stroke * (width / 16.0).clamp(0.65, 1.0)).max(1.0) / eff_zoom;
            draw_tapered_capsule_egui(painter, wt, att.offset, bone_len, r1 + border, r2 + border, outline_color, view, eff_zoom);
        }
        ShapeKind::RoundedRect { width, height, radius } => {
            let pts = rounded_rect_points(att.offset, *width, *height, *radius, 4);
            let screen_pts: Vec<Pos2> = pts
                .into_iter()
                .map(|p| view.world_to_screen(wt.transform_point(p)))
                .collect();
            painter.add(Shape::convex_polygon(
                screen_pts,
                outline_color,
                Stroke::new(base_stroke * 1.9, outline_color),
            ));
        }
        ShapeKind::Circle { radius } => {
            let c = view.world_to_screen(wt.transform_point(att.offset));
            painter.circle_filled(c, radius * eff_zoom + base_stroke, outline_color);
        }
        ShapeKind::Head { .. } => {}
    }
}

fn draw_attachment_fill(
    painter: &Painter,
    bone_id: u32,
    att: &Attachment,
    bone_len: f32,
    wt: WorldTransform,
    view: &ViewTransform,
    eff_zoom: f32,
) {
    let fill = to_color32(att.fill);

    match &att.kind {
        ShapeKind::Capsule { width } => {
            let (r1, r2) = limb_radii(bone_id, *width);
            draw_tapered_capsule_egui(painter, wt, att.offset, bone_len, r1, r2, fill, view, eff_zoom);
        }
        ShapeKind::RoundedRect { width, height, radius } => {
            let pts = rounded_rect_points(att.offset, *width, *height, *radius, 4);
            let screen_pts: Vec<Pos2> = pts
                .into_iter()
                .map(|p| view.world_to_screen(wt.transform_point(p)))
                .collect();
            painter.add(Shape::convex_polygon(screen_pts, fill, Stroke::NONE));
        }
        ShapeKind::Circle { radius } => {
            let c = view.world_to_screen(wt.transform_point(att.offset));
            painter.circle_filled(c, radius * eff_zoom, fill);
        }
        ShapeKind::Head { .. } => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cartoon_head(
    painter: &Painter,
    wt: WorldTransform,
    offset: Vec2f,
    radius: f32,
    skin_rgba: ColorRgba,
    stroke: Stroke,
    character: &Character,
    view: &ViewTransform,
    eff_zoom: f32,
) {
    let skin = to_color32(skin_rgba);
    let r = radius * eff_zoom;
    let center = view.world_to_screen(wt.transform_point(offset));
    let hair_color = to_color32(character.hair_color);
    let hp = |up: f32, right: f32| {
        view.world_to_screen(wt.transform_point(Vec2f::new(offset.x + up, offset.y + right)))
    };

    // Ponytail / hair bun behind head
    if character.hair_style == HairStyle::Ponytail {
        let p = hp(10.0, -radius * 1.15);
        painter.circle(p, r * 0.42, hair_color, stroke);
    } else if character.hair_style == HairStyle::Bun {
        let p = hp(24.0, -radius * 1.02);
        painter.circle(p, r * 0.34, hair_color, stroke);
    }

    // Ears
    let ear_l = hp(-2.0, -radius * 0.96);
    let ear_r = hp(-2.0, radius * 0.96);
    painter.circle(ear_l, r * 0.22, skin, stroke);
    painter.circle(ear_r, r * 0.22, skin, stroke);

    // Head circle with soft cel shading
    painter.circle(center, r, darken(skin_rgba, 0.08), stroke);
    painter.circle_filled(hp(radius * 0.07, -radius * 0.06), r * 0.90, skin);

    // Hair styles (cleanly above eyebrows/eyes)
    match character.hair_style {
        HairStyle::ShortCap | HairStyle::Ponytail | HairStyle::Bun => {
            let hair_pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14.0;
                    let angle = -1.18 + t * 2.36;
                    let rad = radius * 1.04;
                    hp(rad * angle.cos() + 10.0, rad * angle.sin())
                })
                .collect();
            painter.add(Shape::convex_polygon(hair_pts, hair_color, Stroke::NONE));
        }
        HairStyle::Spiky => {
            let dome: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14.0;
                    let angle = -1.18 + t * 2.36;
                    let rad = radius * 1.04;
                    hp(rad * angle.cos() + 10.0, rad * angle.sin())
                })
                .collect();
            painter.add(Shape::convex_polygon(dome, hair_color, Stroke::NONE));
            let spikes: [(f32, f32, f32); 3] = [
                (-radius * 0.45, radius * 1.28, -radius * 0.15),
                (-radius * 0.10, radius * 1.42, radius * 0.22),
                (radius * 0.22, radius * 1.26, radius * 0.56),
            ];
            for (b0, tip_h, b1) in spikes {
                let mid = (b0 + b1) * 0.5;
                painter.add(Shape::convex_polygon(
                    vec![hp(radius * 0.72, b0), hp(tip_h, mid), hp(radius * 0.72, b1)],
                    hair_color,
                    Stroke::NONE,
                ));
            }
        }
        HairStyle::Curly => {
            let dome: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    let angle = -1.12 + t * 2.24;
                    let rad = radius * 0.96;
                    hp(rad * angle.cos() + 12.0, rad * angle.sin())
                })
                .collect();
            painter.add(Shape::convex_polygon(dome, hair_color, Stroke::NONE));
            for a in [-0.95_f32, -0.48, 0.0, 0.48, 0.95] {
                let p = hp(radius * 0.94 * a.cos() + 8.0, radius * 0.94 * a.sin());
                painter.circle_filled(p, r * 0.28, hair_color);
            }
        }
        HairStyle::Cap => {
            let dome: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14.0;
                    let angle = -1.22 + t * 2.44;
                    let rad = radius * 1.07;
                    hp(rad * angle.cos() + 12.0, rad * angle.sin())
                })
                .collect();
            painter.add(Shape::convex_polygon(dome, hair_color, Stroke::NONE));
            let brim_pts = rounded_rect_points(
                Vec2f::new(offset.x + radius * 0.44, offset.y + radius * 0.55),
                14.0,
                radius * 1.02,
                6.0,
                3,
            );
            let sbrim: Vec<Pos2> = brim_pts.into_iter().map(|p| view.world_to_screen(wt.transform_point(p))).collect();
            painter.add(Shape::convex_polygon(sbrim, hair_color, Stroke::NONE));
        }
    }

    // Expressive eyebrows driven by `Expression`
    let brow_up = radius * 0.40;
    let eye_spread = radius * 0.34;
    let brow_stroke = Stroke::new((2.6 * eff_zoom).max(1.2), Color32::from_rgb(42, 34, 48));
    let (brow_dy, inner_tilt) = match character.expression {
        Expression::Normal => (0.0, 0.0),
        Expression::Happy => (2.0, 1.8),
        Expression::Surprised => (6.5, 2.5),
        Expression::Angry => (-3.5, -4.5),
        Expression::Sad => (1.5, 4.0),
    };
    for sign in [-1.0_f32, 1.0] {
        painter.line_segment(
            [
                hp(brow_up + brow_dy + sign * inner_tilt, sign * eye_spread - 7.5),
                hp(brow_up + brow_dy - sign * inner_tilt, sign * eye_spread + 7.5),
            ],
            brow_stroke,
        );
    }
    if character.has_bindi {
        painter.circle_filled(hp(radius * 0.30, 0.0), (3.2 * eff_zoom).max(1.8), Color32::from_rgb(208, 36, 46));
    }

    // Eyes
    let eye_up = radius * 0.14;
    if character.blinking {
        let blink_stroke = Stroke::new((2.8 * eff_zoom).max(1.2), Color32::from_rgb(42, 34, 48));
        painter.line_segment([hp(eye_up, -eye_spread - 8.0), hp(eye_up, -eye_spread + 8.0)], blink_stroke);
        painter.line_segment([hp(eye_up, eye_spread - 8.0), hp(eye_up, eye_spread + 8.0)], blink_stroke);
    } else {
        let ew = r * if character.expression == Expression::Surprised { 0.20 } else { 0.17 };
        for sign in [-1.0_f32, 1.0] {
            let eye = hp(eye_up, sign * eye_spread);
            painter.circle(
                eye,
                ew,
                Color32::WHITE,
                Stroke::new((1.6 * eff_zoom).max(0.8), Color32::from_rgb(42, 34, 48)),
            );
            painter.circle_filled(hp(eye_up - 1.0, sign * eye_spread + 2.0), ew * 0.55, Color32::from_rgb(36, 30, 42));
            painter.circle_filled(hp(eye_up + 2.0, sign * eye_spread + 4.0), ew * 0.22, Color32::WHITE);
        }
    }

    // Cheek blush & nose
    let blush = Color32::from_rgba_unmultiplied(245, 132, 132, 95);
    painter.circle_filled(hp(-radius * 0.12, -radius * 0.52), r * 0.14, blush);
    painter.circle_filled(hp(-radius * 0.12, radius * 0.52), r * 0.14, blush);
    painter.circle_filled(hp(-radius * 0.06, 0.0), r * 0.075, darken(skin_rgba, 0.14));

    if character.has_beard {
        painter.add(Shape::ellipse_filled(hp(-radius * 0.68, 0.0), Vec2::new(r * 0.58, r * 0.34), hair_color));
        painter.circle_filled(hp(-radius * 0.45, -radius * 0.52), r * 0.22, hair_color);
        painter.circle_filled(hp(-radius * 0.45, radius * 0.52), r * 0.22, hair_color);
    }
    if character.has_mustache {
        let ms = Stroke::new((6.8 * eff_zoom).max(3.2), hair_color);
        painter.line_segment([hp(-radius * 0.20, 0.0), hp(-radius * 0.26, -13.0)], ms);
        painter.line_segment([hp(-radius * 0.20, 0.0), hp(-radius * 0.26, 13.0)], ms);
    }

    // Mouth viseme
    let m_stroke = Stroke::new((2.6 * eff_zoom).max(1.2), Color32::from_rgb(42, 34, 48));
    let m_fill = Color32::from_rgb(168, 52, 62);
    let m_up = -radius * 0.42;

    match character.mouth_shape {
        MouthShape::Closed => {
            painter.line_segment([hp(m_up, -12.0), hp(m_up, 12.0)], m_stroke);
        }
        MouthShape::Smile => {
            let pts: Vec<Pos2> = (0..=8)
                .map(|i| {
                    let t = (i as f32 / 8.0) * 2.0 - 1.0;
                    hp(m_up + t * t * 7.0 - 3.0, t * 14.0)
                })
                .collect();
            painter.add(Shape::line(pts, m_stroke));
        }
        MouthShape::Small => {
            painter.circle(hp(m_up, 0.0), r * 0.11, m_fill, m_stroke);
        }
        MouthShape::Open => {
            let pts = rounded_rect_points(Vec2f::new(offset.x + m_up, offset.y), 18.0, 22.0, 8.0, 4);
            let spts: Vec<Pos2> = pts.into_iter().map(|p| view.world_to_screen(wt.transform_point(p))).collect();
            painter.add(Shape::convex_polygon(spts, m_fill, m_stroke));
        }
        MouthShape::Wide => {
            let pts = rounded_rect_points(Vec2f::new(offset.x + m_up, offset.y), 11.0, 30.0, 5.0, 4);
            let spts: Vec<Pos2> = pts.into_iter().map(|p| view.world_to_screen(wt.transform_point(p))).collect();
            painter.add(Shape::convex_polygon(spts, m_fill, m_stroke));
        }
        MouthShape::Round => {
            painter.circle(hp(m_up, 0.0), r * 0.17, m_fill, m_stroke);
        }
    }
}

fn rounded_rect_points(center: Vec2f, width: f32, height: f32, radius: f32, segs: usize) -> Vec<Vec2f> {
    let hw = width * 0.5;
    let hh = height * 0.5;
    let r = radius.min(hw).min(hh);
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
            pts.push(Vec2f::new(center.x + cx + r * a.cos(), center.y + cy + r * a.sin()));
        }
    }
    pts
}

fn draw_bones(
    painter: &Painter,
    character: &Character,
    world: &std::collections::HashMap<u32, WorldTransform>,
    view: &ViewTransform,
    selected_bone: Option<u32>,
) {
    let eff_zoom = view.zoom * character.scale;
    for bone in &character.bones {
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

        let p0 = view.world_to_screen(wt.transform_point(Vec2f::new(0.0, 0.0)));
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
    world: &std::collections::HashMap<u32, WorldTransform>,
    view: &ViewTransform,
    active_ik: Option<usize>,
    hovered_ik: Option<usize>,
) {
    for (idx, chain) in DEFAULT_IK_CHAINS.iter().enumerate() {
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
