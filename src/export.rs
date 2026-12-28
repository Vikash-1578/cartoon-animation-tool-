use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::anim::AnimationClip;
use crate::model::{
    Attachment, Character, ColorRgba, Expression, HairStyle, MouthShape, OutfitKind, PlaceKind,
    Prop, PropKind, Scene, ShapeKind, SpriteLayer, Stroke2D, Vec2f,
};
use crate::rig::{solve_fk, WorldTransform};
use crate::sprites::{sample_bilinear, ImageCache};

#[derive(Debug, Clone)]
pub struct ExportConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            fps: 30,
        }
    }
}

/// Fast anti-aliased RGBA pixel canvas for headless high-resolution cartoon rendering.
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, color: ColorRgba, cov: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let a = (color.a as f32 / 255.0) * cov.clamp(0.0, 1.0);
        if a <= 0.002 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let inv = 1.0 - a;
        self.pixels[idx] = (self.pixels[idx] as f32 * inv + color.r as f32 * a).clamp(0.0, 255.0) as u8;
        self.pixels[idx + 1] =
            (self.pixels[idx + 1] as f32 * inv + color.g as f32 * a).clamp(0.0, 255.0) as u8;
        self.pixels[idx + 2] =
            (self.pixels[idx + 2] as f32 * inv + color.b as f32 * a).clamp(0.0, 255.0) as u8;
        self.pixels[idx + 3] = 255;
    }

    pub fn fill_vertical_gradient(&mut self, top: ColorRgba, bottom: ColorRgba) {
        let h = self.height.max(1) as f32;
        let w = self.width as usize;
        for y in 0..self.height as usize {
            let t = y as f32 / h;
            let r = (top.r as f32 + (bottom.r as f32 - top.r as f32) * t) as u8;
            let g = (top.g as f32 + (bottom.g as f32 - top.g as f32) * t) as u8;
            let b = (top.b as f32 + (bottom.b as f32 - top.b as f32) * t) as u8;
            let row = y * w * 4;
            for x in 0..w {
                let i = row + x * 4;
                self.pixels[i] = r;
                self.pixels[i + 1] = g;
                self.pixels[i + 2] = b;
                self.pixels[i + 3] = 255;
            }
        }
    }

    pub fn fill_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: ColorRgba) {
        let min_x = x0.floor().max(0.0) as i32;
        let min_y = y0.floor().max(0.0) as i32;
        let max_x = x1.ceil().min(self.width as f32 - 1.0) as i32;
        let max_y = y1.ceil().min(self.height as f32 - 1.0) as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                self.blend_px(x, y, color, 1.0);
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: ColorRgba) {
        if r <= 0.1 {
            return;
        }
        let pad = r + 1.5;
        let min_x = (cx - pad).floor().max(0.0) as i32;
        let min_y = (cy - pad).floor().max(0.0) as i32;
        let max_x = (cx + pad).ceil().min(self.width as f32 - 1.0) as i32;
        let max_y = (cy + pad).ceil().min(self.height as f32 - 1.0) as i32;
        for y in min_y..=max_y {
            let dy = y as f32 + 0.5 - cy;
            for x in min_x..=max_x {
                let dx = x as f32 + 0.5 - cx;
                let d = (dx * dx + dy * dy).sqrt() - r;
                if d < 1.0 {
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, thickness: f32, color: ColorRgba) {
        if r <= 0.1 || thickness <= 0.1 {
            return;
        }
        let half = thickness * 0.5;
        let pad = r + half + 1.5;
        let min_x = (cx - pad).floor().max(0.0) as i32;
        let min_y = (cy - pad).floor().max(0.0) as i32;
        let max_x = (cx + pad).ceil().min(self.width as f32 - 1.0) as i32;
        let max_y = (cy + pad).ceil().min(self.height as f32 - 1.0) as i32;
        for y in min_y..=max_y {
            let dy = y as f32 + 0.5 - cy;
            for x in min_x..=max_x {
                let dx = x as f32 + 0.5 - cx;
                let d = ((dx * dx + dy * dy).sqrt() - r).abs() - half;
                if d < 1.0 {
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    pub fn fill_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: ColorRgba) {
        if rx <= 0.2 || ry <= 0.2 {
            return;
        }
        let min_x = (cx - rx - 1.5).floor().max(0.0) as i32;
        let min_y = (cy - ry - 1.5).floor().max(0.0) as i32;
        let max_x = (cx + rx + 1.5).ceil().min(self.width as f32 - 1.0) as i32;
        let max_y = (cy + ry + 1.5).ceil().min(self.height as f32 - 1.0) as i32;
        for y in min_y..=max_y {
            let ny = (y as f32 + 0.5 - cy) / ry;
            for x in min_x..=max_x {
                let nx = (x as f32 + 0.5 - cx) / rx;
                let q = (nx * nx + ny * ny).sqrt();
                let d = (q - 1.0) * rx.min(ry);
                if d < 1.0 {
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    pub fn fill_tapered_capsule(
        &mut self,
        ax: f32,
        ay: f32,
        r1: f32,
        bx: f32,
        by: f32,
        r2: f32,
        color: ColorRgba,
    ) {
        let max_r = r1.max(r2);
        if max_r <= 0.1 {
            return;
        }
        let pad = max_r + 1.5;
        let min_x = (ax.min(bx) - pad).floor().max(0.0) as i32;
        let min_y = (ay.min(by) - pad).floor().max(0.0) as i32;
        let max_x = (ax.max(bx) + pad).ceil().min(self.width as f32 - 1.0) as i32;
        let max_y = (ay.max(by) + pad).ceil().min(self.height as f32 - 1.0) as i32;

        let bax = bx - ax;
        let bay = by - ay;
        let l2 = bax * bax + bay * bay;
        if l2 < 1e-4 {
            self.fill_circle(ax, ay, max_r, color);
            return;
        }
        let rr = r1 - r2;
        let a2 = (l2 - rr * rr).max(1e-4);
        let il2 = 1.0 / l2;
        let rr_sign = if rr >= 0.0 { 1.0 } else { -1.0 };

        for y in min_y..=max_y {
            let py = y as f32 + 0.5;
            let pay = py - ay;
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let pax = px - ax;
                let proj = pax * bax + pay * bay;
                let z = proj - l2;
                let xvx = pax * l2 - bax * proj;
                let xvy = pay * l2 - bay * proj;
                let x2 = xvx * xvx + xvy * xvy;
                let y2 = proj * proj * l2;
                let z2 = z * z * l2;
                let k = rr_sign * rr * rr * x2;

                let d = if z.signum() * a2 * z2 > k {
                    (x2 + z2).sqrt() * il2 - r2
                } else if proj.signum() * a2 * y2 < k {
                    (x2 + y2).sqrt() * il2 - r1
                } else {
                    ((x2 * a2 * il2).sqrt() + proj * rr) * il2 - r1
                };

                if d < 1.0 {
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    pub fn fill_capsule(&mut self, ax: f32, ay: f32, bx: f32, by: f32, radius: f32, color: ColorRgba) {
        if radius <= 0.1 {
            return;
        }
        let pad = radius + 1.5;
        let min_x = ax.min(bx).sub_pad(pad).floor().max(0.0) as i32;
        let min_y = ay.min(by).sub_pad(pad).floor().max(0.0) as i32;
        let max_x = (ax.max(bx) + pad).ceil().min(self.width as f32 - 1.0) as i32;
        let max_y = (ay.max(by) + pad).ceil().min(self.height as f32 - 1.0) as i32;

        let abx = bx - ax;
        let aby = by - ay;
        let ab_sq = (abx * abx + aby * aby).max(1e-5);

        for y in min_y..=max_y {
            let py = y as f32 + 0.5;
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let pax = px - ax;
                let pay = py - ay;
                let t = ((pax * abx + pay * aby) / ab_sq).clamp(0.0, 1.0);
                let dx = pax - abx * t;
                let dy = pay - aby * t;
                let d = (dx * dx + dy * dy).sqrt() - radius;
                if d < 1.0 {
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    /// Filled oriented rounded box centered at `(cx, cy)` with rotation `rot` (radians).
    #[allow(clippy::too_many_arguments)]
    pub fn fill_oriented_rounded_rect(
        &mut self,
        cx: f32,
        cy: f32,
        width: f32,
        height: f32,
        corner_r: f32,
        rot: f32,
        color: ColorRgba,
    ) {
        let hw = width * 0.5;
        let hh = height * 0.5;
        let r = corner_r.min(hw).min(hh).max(0.0);
        let max_extent = (hw * hw + hh * hh).sqrt() + 2.0;

        let min_x = (cx - max_extent).floor().max(0.0) as i32;
        let min_y = (cy - max_extent).floor().max(0.0) as i32;
        let max_x = (cx + max_extent).ceil().min(self.width as f32 - 1.0) as i32;
        let max_y = (cy + max_extent).ceil().min(self.height as f32 - 1.0) as i32;

        let (sin, cos) = rot.sin_cos();
        let bx = (hw - r).max(0.0);
        let by = (hh - r).max(0.0);

        for y in min_y..=max_y {
            let py = y as f32 + 0.5 - cy;
            for x in min_x..=max_x {
                let px = x as f32 + 0.5 - cx;
                // Rotate into local box frame
                let lx = (px * cos + py * sin).abs();
                let ly = (-px * sin + py * cos).abs();
                let qx = (lx - bx).max(0.0);
                let qy = (ly - by).max(0.0);
                let outside = (qx * qx + qy * qy).sqrt();
                let inside = (lx - bx).max(ly - by).min(0.0);
                let d = outside + inside - r;
                if d < 1.0 {
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    pub fn fill_polygon(&mut self, pts: &[(f32, f32)], color: ColorRgba) {
        if pts.len() < 3 {
            return;
        }
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for &(x, y) in pts {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        let x0 = min_x.floor().max(0.0) as i32;
        let y0 = min_y.floor().max(0.0) as i32;
        let x1 = max_x.ceil().min(self.width as f32 - 1.0) as i32;
        let y1 = max_y.ceil().min(self.height as f32 - 1.0) as i32;

        for y in y0..=y1 {
            for x in x0..=x1 {
                // 2x2 sub-pixel supersampling for smooth anti-aliased polygon edges.
                let mut hits = 0u8;
                for sy in [0.25_f32, 0.75] {
                    for sx in [0.25_f32, 0.75] {
                        if point_in_poly(x as f32 + sx, y as f32 + sy, pts) {
                            hits += 1;
                        }
                    }
                }
                if hits > 0 {
                    self.blend_px(x, y, color, hits as f32 * 0.25);
                }
            }
        }
    }
}

trait SubPad {
    fn sub_pad(self, pad: f32) -> f32;
}
impl SubPad for f32 {
    fn sub_pad(self, pad: f32) -> f32 {
        self - pad
    }
}

fn point_in_poly(x: f32, y: f32, pts: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        let intersect = ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi + 1e-6) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

struct ExportView {
    cx: f32,
    cy: f32,
    pan: Vec2f,
    zoom: f32,
}

impl ExportView {
    fn to_px(&self, p: Vec2f) -> (f32, f32) {
        (
            self.cx + (p.x - self.pan.x) * self.zoom,
            self.cy + (p.y - self.pan.y) * self.zoom,
        )
    }
}

/// Renders one complete frame of `scene` at `(width x height)` into an RGBA buffer.
#[allow(dead_code)]
pub fn render_frame_rgba(scene: &Scene, width: u32, height: u32) -> Vec<u8> {
    render_frame_rgba_at(scene, width, height, 0.0)
}

/// Renders one complete frame at animation time `time_sec` (enables animated fire & rising steam VFX,
/// custom PNG/JPG background, bone-attached sprite cutouts, and freehand Grease Pencil strokes).
#[allow(dead_code)]
pub fn render_frame_rgba_at(scene: &Scene, width: u32, height: u32, time_sec: f32) -> Vec<u8> {
    let mut cache = ImageCache::default();
    render_frame_rgba_cached(scene, width, height, time_sec, &mut cache)
}

pub fn render_frame_rgba_cached(
    scene: &Scene,
    width: u32,
    height: u32,
    time_sec: f32,
    cache: &mut ImageCache,
) -> Vec<u8> {
    let mut canvas = Canvas::new(width, height);
    let base_zoom = (width as f32 / 860.0).min(height as f32 / 500.0);
    let view = ExportView {
        cx: width as f32 * 0.5,
        cy: height as f32 * 0.54,
        pan: scene.camera.position,
        zoom: (base_zoom * scene.camera.zoom).max(0.2),
    };

    draw_export_background(&mut canvas, scene, &view, time_sec);

    // Optional user-imported custom background PNG/JPG image
    if let Some(ref bg_path) = scene.bg_image_path {
        if let Some(img) = cache.get_or_load(bg_path) {
            blit_bg_cover(&mut canvas, img);
        }
    }

    for prop in &scene.props {
        if prop.behind {
            draw_export_prop(&mut canvas, prop, &view, time_sec);
        }
    }

    let mut char_worlds: std::collections::HashMap<u32, std::collections::HashMap<u32, WorldTransform>> =
        std::collections::HashMap::new();
    for ch in &scene.characters {
        char_worlds.insert(ch.id, solve_fk(ch));
    }

    if scene.show_builtin_shapes {
        for ch in &scene.characters {
            let (sx, sy) = view.to_px(Vec2f::new(ch.root_position.x, ch.root_position.y + 138.0 * ch.scale));
            canvas.fill_ellipse(
                sx,
                sy,
                56.0 * view.zoom * ch.scale,
                9.5 * view.zoom * ch.scale,
                ColorRgba::rgba(16, 36, 18, 72),
            );
        }

        for ch in &scene.characters {
            draw_export_character(&mut canvas, ch, &view);
        }
    }

    // Custom imported PNG/JPG cutout sprites (world or bone-attached)
    let mut sprites_sorted: Vec<&SpriteLayer> = scene.sprites.iter().filter(|s| s.visible).collect();
    sprites_sorted.sort_by_key(|s| s.z_order);
    for sprite in sprites_sorted {
        if let Some(img) = cache.get_or_load(&sprite.path) {
            blit_sprite_layer(&mut canvas, sprite, img, &char_worlds, &view);
        }
    }

    // User-drawn freehand strokes (world or bone-attached)
    let mut strokes_sorted: Vec<&Stroke2D> = scene.strokes.iter().collect();
    strokes_sorted.sort_by_key(|s| s.z_order);
    for stroke in strokes_sorted {
        draw_export_stroke(&mut canvas, stroke, &char_worlds, &view);
    }

    for prop in &scene.props {
        if !prop.behind {
            draw_export_prop(&mut canvas, prop, &view, time_sec);
        }
    }

    // Main layered foreground jungle canopy in top corners for cinematic frame depth!
    if scene.place == PlaceKind::JungleVillage && scene.bg_image_path.is_none() {
        let leaf_dark = ColorRgba::rgb(34, 92, 42);
        let leaf_mid = ColorRgba::rgb(52, 128, 52);
        let leaf_hi = ColorRgba::rgb(96, 174, 68);
        for (fx, fy, fr) in [
            (-420.0, -235.0, 88.0), (-340.0, -255.0, 74.0), (-445.0, -165.0, 62.0),
            (420.0, -235.0, 88.0), (340.0, -255.0, 74.0), (445.0, -165.0, 62.0),
        ] {
            let (lx, ly) = view.to_px(Vec2f::new(fx, fy));
            canvas.fill_circle(lx, ly, fr * view.zoom, leaf_dark);
            canvas.fill_circle(lx + if fx < 0.0 { 10.0 } else { -10.0 } * view.zoom, ly + 8.0 * view.zoom, fr * 0.68 * view.zoom, leaf_mid);
            canvas.fill_circle(lx + if fx < 0.0 { 18.0 } else { -18.0 } * view.zoom, ly + 14.0 * view.zoom, fr * 0.34 * view.zoom, leaf_hi);
        }
    }

    canvas.pixels
}

fn blit_bg_cover(canvas: &mut Canvas, img: &image::RgbaImage) {
    let cw = canvas.width as f32;
    let ch = canvas.height as f32;
    let src_aspect = (img.width() as f32 / img.height().max(1) as f32).max(0.01);
    let dst_aspect = (cw / ch.max(1.0)).max(0.01);

    let (u0, u_span, v0, v_span) = if src_aspect > dst_aspect {
        let frac = dst_aspect / src_aspect;
        ((1.0 - frac) * 0.5, frac, 0.0, 1.0)
    } else {
        let frac = src_aspect / dst_aspect;
        (0.0, 1.0, (1.0 - frac) * 0.5, frac)
    };

    for y in 0..canvas.height {
        let v = v0 + (y as f32 / ch.max(1.0)) * v_span;
        for x in 0..canvas.width {
            let u = u0 + (x as f32 / cw.max(1.0)) * u_span;
            let px = sample_bilinear(img, u, v);
            let col = ColorRgba::rgba(px[0] as u8, px[1] as u8, px[2] as u8, px[3] as u8);
            canvas.blend_px(x as i32, y as i32, col, 1.0);
        }
    }
}

fn blit_sprite_layer(
    canvas: &mut Canvas,
    sprite: &SpriteLayer,
    img: &image::RgbaImage,
    char_worlds: &std::collections::HashMap<u32, std::collections::HashMap<u32, WorldTransform>>,
    view: &ExportView,
) {
    let hw = img.width() as f32 * 0.5 * sprite.scale;
    let hh = img.height() as f32 * 0.5 * sprite.scale;
    let (s, c) = sprite.rotation.sin_cos();

    // Compute world-to-sprite inverse via corner projection
    let parent_wt = match (sprite.character_id, sprite.bone_id) {
        (Some(cid), Some(bid)) => char_worlds.get(&cid).and_then(|w| w.get(&bid)).copied(),
        _ => None,
    };

    let world_origin = |p: Vec2f| -> (f32, f32) {
        let px = if sprite.flip_x { -p.x } else { p.x };
        let rx = sprite.offset.x + px * c - p.y * s;
        let ry = sprite.offset.y + px * s + p.y * c;
        let wp = parent_wt.map(|wt| wt.transform_point(Vec2f::new(rx, ry))).unwrap_or(Vec2f::new(rx, ry));
        view.to_px(wp)
    };

    let corners = [
        world_origin(Vec2f::new(-hw, -hh)),
        world_origin(Vec2f::new(hw, -hh)),
        world_origin(Vec2f::new(hw, hh)),
        world_origin(Vec2f::new(-hw, hh)),
    ];

    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for &(x, y) in &corners {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }

    let x0 = min_x.floor().max(0.0) as i32;
    let y0 = min_y.floor().max(0.0) as i32;
    let x1 = max_x.ceil().min(canvas.width as f32 - 1.0) as i32;
    let y1 = max_y.ceil().min(canvas.height as f32 - 1.0) as i32;

    // Affine inverse from screen basis (p0 -> p1 = +u, p0 -> p3 = +v)
    let ux = corners[1].0 - corners[0].0;
    let uy = corners[1].1 - corners[0].1;
    let vx = corners[3].0 - corners[0].0;
    let vy = corners[3].1 - corners[0].1;
    let det = ux * vy - uy * vx;
    if det.abs() < 1e-4 {
        return;
    }
    let inv_det = 1.0 / det;
    let opacity = sprite.opacity.clamp(0.0, 1.0);

    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - corners[0].1;
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - corners[0].0;
            let u = (dx * vy - dy * vx) * inv_det;
            let v = (ux * dy - uy * dx) * inv_det;
            if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                let sp = sample_bilinear(img, u, v);
                if sp[3] > 2.0 {
                    let col = ColorRgba::rgba(sp[0] as u8, sp[1] as u8, sp[2] as u8, (sp[3] * opacity) as u8);
                    canvas.blend_px(x, y, col, 1.0);
                }
            }
        }
    }
}

fn draw_export_stroke(
    canvas: &mut Canvas,
    stroke: &Stroke2D,
    char_worlds: &std::collections::HashMap<u32, std::collections::HashMap<u32, WorldTransform>>,
    view: &ExportView,
) {
    if stroke.points.len() < 2 {
        return;
    }
    let bone_wt = match (stroke.character_id, stroke.bone_id) {
        (Some(cid), Some(bid)) => char_worlds.get(&cid).and_then(|w| w.get(&bid)),
        _ => None,
    };
    let r = (stroke.thickness * 0.5 * view.zoom).max(0.6);
    for win in stroke.points.windows(2) {
        let wa = bone_wt.map(|wt| wt.transform_point(win[0])).unwrap_or(win[0]);
        let wb = bone_wt.map(|wt| wt.transform_point(win[1])).unwrap_or(win[1]);
        let (ax, ay) = view.to_px(wa);
        let (bx, by) = view.to_px(wb);
        canvas.fill_capsule(ax, ay, bx, by, r, stroke.color);
    }
}

fn draw_export_background(canvas: &mut Canvas, scene: &Scene, view: &ExportView, time_sec: f32) {
    canvas.fill_vertical_gradient(scene.sky_top, scene.sky_bottom);
    let w = canvas.width as f32;
    let h = canvas.height as f32;
    let (_, ground_y) = view.to_px(Vec2f::new(0.0, 183.0));

    match scene.place {
        PlaceKind::SunnyPark => {
            let (sx, sy) = view.to_px(Vec2f::new(260.0, -185.0));
            canvas.fill_circle(sx, sy, 52.0 * view.zoom, ColorRgba::rgba(255, 244, 150, 110));
            canvas.fill_circle(sx, sy, 36.0 * view.zoom, ColorRgba::rgb(255, 224, 92));

            draw_export_cloud(canvas, view, Vec2f::new(-240.0, -165.0), 1.0);
            draw_export_cloud(canvas, view, Vec2f::new(70.0, -145.0), 0.78);

            let (h1x, h1y) = view.to_px(Vec2f::new(-190.0, 395.0));
            canvas.fill_circle(h1x, h1y, 290.0 * view.zoom, scene.hill_color);
            let (h2x, h2y) = view.to_px(Vec2f::new(240.0, 425.0));
            canvas.fill_circle(h2x, h2y, 260.0 * view.zoom, scene.hill_color);
        }
        PlaceKind::JungleVillage => {
            // Soft warm glowing sun halo behind horizon clouds
            let (sun_x, sun_y) = view.to_px(Vec2f::new(-180.0, -145.0));
            canvas.fill_circle(sun_x, sun_y, 95.0 * view.zoom, ColorRgba::rgba(255, 244, 178, 42));
            canvas.fill_circle(sun_x, sun_y, 48.0 * view.zoom, ColorRgba::rgba(255, 248, 200, 125));

            // Soft drifting clouds
            let drift = (time_sec * 6.0).sin() * 14.0;
            draw_export_cloud(canvas, view, Vec2f::new(-120.0 + drift, -175.0), 0.92);
            draw_export_cloud(canvas, view, Vec2f::new(190.0 - drift * 0.6, -155.0), 0.78);
            draw_export_cloud(canvas, view, Vec2f::new(-330.0 + drift * 0.4, -135.0), 0.62);

            // Layer 1: Far misty jungle forest silhouette
            let far_col = ColorRgba::rgba(116, 178, 144, 170);
            for (fx, fy, fr) in [
                (-410.0, 112.0, 96.0),
                (-305.0, 88.0, 108.0),
                (-195.0, 108.0, 92.0),
                (-85.0, 92.0, 106.0),
                (35.0, 108.0, 94.0),
                (145.0, 90.0, 110.0),
                (260.0, 104.0, 96.0),
                (370.0, 92.0, 108.0),
            ] {
                let (cx, cy) = view.to_px(Vec2f::new(fx, fy));
                canvas.fill_circle(cx, cy, fr * view.zoom, far_col);
            }

            // Layer 2: Midground lush jungle canopy with sunlit upper crests
            let mid_dark = ColorRgba::rgb(52, 118, 62);
            let mid_lit = ColorRgba::rgb(82, 156, 74);
            for (tx, ty, tr) in [
                (-370.0, 130.0, 92.0),
                (-235.0, 148.0, 74.0),
                (-90.0, 145.0, 78.0),
                (65.0, 140.0, 86.0),
                (200.0, 145.0, 80.0),
                (345.0, 128.0, 96.0),
            ] {
                let (cx, cy) = view.to_px(Vec2f::new(tx, ty));
                canvas.fill_circle(cx, cy, tr * view.zoom, mid_dark);
                canvas.fill_circle(cx - 8.0 * view.zoom, cy - 16.0 * view.zoom, tr * 0.72 * view.zoom, mid_lit);
            }

            // Midground rolling village hills
            let (h1x, h1y) = view.to_px(Vec2f::new(-220.0, 410.0));
            canvas.fill_circle(h1x, h1y, 290.0 * view.zoom, scene.hill_color);
            let (h2x, h2y) = view.to_px(Vec2f::new(260.0, 425.0));
            canvas.fill_circle(h2x, h2y, 280.0 * view.zoom, scene.hill_color);

            // Golden diagonal sunlight rays (god-rays)
            for (ox, spread) in [(-310.0_f32, 72.0), (-110.0, 62.0), (120.0, 70.0)] {
                let (x0, y0) = view.to_px(Vec2f::new(ox, -280.0));
                let (x1, y1) = view.to_px(Vec2f::new(ox + spread, -280.0));
                let (x2, y2) = view.to_px(Vec2f::new(ox + spread + 185.0, 210.0));
                let (x3, y3) = view.to_px(Vec2f::new(ox + 125.0, 210.0));
                canvas.fill_polygon(&[(x0, y0), (x1, y1), (x2, y2), (x3, y3)], ColorRgba::rgba(255, 248, 198, 26));
            }

            // Floating sunlit dust motes
            for i in 0..10 {
                let mx = -320.0 + (i as f32 * 73.0) + (time_sec * 1.1 + i as f32).sin() * 14.0;
                let my = -90.0 + ((i * 53) % 210) as f32 - ((time_sec * 8.0 + i as f32 * 11.0) % 24.0);
                let (px, py) = view.to_px(Vec2f::new(mx, my));
                canvas.fill_circle(px, py, (2.2 + (i % 2) as f32 * 1.2) * view.zoom, ColorRgba::rgba(255, 250, 210, 120));
            }

            // Grass border strip + lush grass tufts along dirt path
            canvas.fill_rect(0.0, ground_y - 12.0 * view.zoom, w, ground_y + 2.0 * view.zoom, ColorRgba::rgb(78, 148, 58));
            canvas.fill_rect(0.0, ground_y - 12.0 * view.zoom, w, ground_y - 7.0 * view.zoom, ColorRgba::rgb(112, 184, 72));
            for gx in (-420..440).step_by(38) {
                let (tx, ty) = view.to_px(Vec2f::new(gx as f32, 180.0));
                canvas.fill_polygon(
                    &[
                        (tx - 6.0 * view.zoom, ty),
                        (tx, ty - 14.0 * view.zoom),
                        (tx + 5.0 * view.zoom, ty),
                    ],
                    ColorRgba::rgb(92, 168, 62),
                );
            }
        }
        PlaceKind::SunsetCity => {
            let (sx, sy) = view.to_px(Vec2f::new(0.0, 120.0));
            canvas.fill_circle(sx, sy, 90.0 * view.zoom, ColorRgba::rgba(255, 200, 110, 95));
            canvas.fill_circle(sx, sy, 62.0 * view.zoom, ColorRgba::rgb(255, 198, 92));

            let buildings = [
                (-380.0, 95.0, 210.0),
                (-270.0, 80.0, 260.0),
                (-175.0, 100.0, 180.0),
                (-60.0, 110.0, 290.0),
                (65.0, 85.0, 220.0),
                (165.0, 105.0, 275.0),
                (285.0, 95.0, 195.0),
            ];
            for (bx, bw, bh) in buildings {
                let (x0, y0) = view.to_px(Vec2f::new(bx, 183.0 - bh));
                let (x1, y1) = view.to_px(Vec2f::new(bx + bw, 183.0));
                canvas.fill_rect(x0, y0, x1, y1, scene.hill_color);
                // Glowing windows
                let mut wy = 183.0 - bh + 22.0;
                while wy < 160.0 {
                    let mut wx = bx + 14.0;
                    while wx < bx + bw - 22.0 {
                        let (wx0, wy0) = view.to_px(Vec2f::new(wx, wy));
                        let (wx1, wy1) = view.to_px(Vec2f::new(wx + 12.0, wy + 16.0));
                        canvas.fill_rect(wx0, wy0, wx1, wy1, ColorRgba::rgba(255, 232, 138, 190));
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
                let (px, py) = view.to_px(Vec2f::new(sx, sy));
                let r = if i % 3 == 0 { 2.8 } else { 1.9 } * view.zoom;
                canvas.fill_circle(px, py, r, ColorRgba::rgb(255, 250, 210));
            }
            let (mx, my) = view.to_px(Vec2f::new(260.0, -175.0));
            canvas.fill_circle(mx, my, 42.0 * view.zoom, ColorRgba::rgba(220, 236, 255, 70));
            canvas.fill_circle(mx, my, 28.0 * view.zoom, ColorRgba::rgb(245, 242, 210));

            for tx in [-340.0, -240.0, -130.0, -20.0, 90.0, 210.0, 320.0] {
                let (bx0, by0) = view.to_px(Vec2f::new(tx - 58.0, 183.0));
                let (bx1, _) = view.to_px(Vec2f::new(tx + 58.0, 183.0));
                let (topx, topy) = view.to_px(Vec2f::new(tx, -30.0));
                canvas.fill_polygon(&[(topx, topy), (bx0, by0), (bx1, by0)], scene.hill_color);
            }
        }
        PlaceKind::Classroom => {
            // Chalkboard
            let (bx0, by0) = view.to_px(Vec2f::new(-220.0, -130.0));
            let (bx1, by1) = view.to_px(Vec2f::new(220.0, 45.0));
            canvas.fill_rect(bx0 - 10.0, by0 - 10.0, bx1 + 10.0, by1 + 10.0, ColorRgba::rgb(132, 86, 48));
            canvas.fill_rect(bx0, by0, bx1, by1, ColorRgba::rgb(42, 92, 64));
            // Baseboard
            let (wx0, wy0) = view.to_px(Vec2f::new(-800.0, 160.0));
            let (wx1, wy1) = view.to_px(Vec2f::new(800.0, 183.0));
            canvas.fill_rect(wx0, wy0, wx1, wy1, scene.hill_color);
        }
        PlaceKind::Studio => {
            let (cx, cy) = view.to_px(Vec2f::new(0.0, 40.0));
            canvas.fill_ellipse(cx, cy, 420.0 * view.zoom, 220.0 * view.zoom, ColorRgba::rgba(255, 255, 255, 90));
        }
    }

    canvas.fill_rect(0.0, ground_y, w, h, scene.ground_color);
    let edge = ColorRgba::rgb(
        scene.ground_color.r.saturating_sub(24),
        scene.ground_color.g.saturating_sub(24),
        scene.ground_color.b.saturating_sub(24),
    );
    canvas.fill_rect(0.0, ground_y, w, ground_y + 3.0 * view.zoom, edge);

    // Rich ground texture pebbles & lower shading on JungleVillage path
    if scene.place == PlaceKind::JungleVillage {
        canvas.fill_rect(0.0, ground_y + 26.0 * view.zoom, w, h, darken(scene.ground_color, 0.14));
        let peb = darken(scene.ground_color, 0.22);
        for (px, py, rx) in [
            (-360.0, 200.0, 10.0), (-210.0, 212.0, 7.0), (-60.0, 204.0, 9.0),
            (85.0, 214.0, 8.0), (225.0, 202.0, 11.0), (355.0, 216.0, 7.0),
        ] {
            let (sx, sy) = view.to_px(Vec2f::new(px, py));
            canvas.fill_ellipse(sx, sy, rx * view.zoom, (rx * 0.42) * view.zoom, peb);
        }
    }
}

fn draw_export_cloud(canvas: &mut Canvas, view: &ExportView, pos: Vec2f, s: f32) {
    let c = ColorRgba::rgba(255, 255, 255, 232);
    let k = s * view.zoom;
    let (x, y) = view.to_px(pos);
    canvas.fill_circle(x, y, 26.0 * k, c);
    canvas.fill_circle(x - 24.0 * k, y + 8.0 * k, 20.0 * k, c);
    canvas.fill_circle(x + 24.0 * k, y + 8.0 * k, 22.0 * k, c);
    canvas.fill_oriented_rounded_rect(x, y + 16.0 * k, 56.0 * k, 22.0 * k, 8.0 * k, 0.0, c);
}

fn draw_export_steam(canvas: &mut Canvas, x: f32, y: f32, s: f32, time_sec: f32) {
    for i in 0..4 {
        let phase = (time_sec * 0.85 + i as f32 * 0.25) % 1.0;
        let rise = phase * 68.0 * s;
        let sway = (phase * 6.28 + i as f32 * 1.6).sin() * 10.0 * s;
        let alpha = ((1.0 - phase) * 145.0) as u8;
        let r = (8.0 + phase * 14.0) * s;
        canvas.fill_circle(x + sway, y - rise, r, ColorRgba::rgba(255, 255, 255, alpha));
    }
}

fn draw_export_prop(canvas: &mut Canvas, prop: &Prop, view: &ExportView, time_sec: f32) {
    let (x, y) = view.to_px(prop.position);
    let s = prop.scale * view.zoom;
    let outline = soft_ink(ColorRgba::rgb(42, 34, 48));

    match prop.kind {
        PropKind::Tree => {
            // Curved tapered trunk with bark shading & exposed roots
            canvas.fill_tapered_capsule(x, y - 4.0 * s, 18.0 * s, x, y - 108.0 * s, 11.0 * s, outline);
            canvas.fill_tapered_capsule(x, y - 4.0 * s, 15.5 * s, x, y - 108.0 * s, 8.8 * s, ColorRgba::rgb(122, 80, 48));
            canvas.fill_tapered_capsule(x - 4.0 * s, y - 8.0 * s, 6.0 * s, x - 3.0 * s, y - 100.0 * s, 3.0 * s, ColorRgba::rgb(154, 108, 66));
            // Multi-tone lush leafy canopy
            let leaf_dark = darken(prop.color, 0.24);
            let leaf_hi = lighten(prop.color, 0.24);
            for (dx, dy, r) in [(-42.0, -98.0, 38.0), (42.0, -98.0, 38.0), (0.0, -110.0, 48.0), (-22.0, -138.0, 42.0), (24.0, -136.0, 40.0)] {
                canvas.fill_circle(x + dx * s, y + dy * s, r * s, leaf_dark);
            }
            for (dx, dy, r) in [(-38.0, -104.0, 32.0), (38.0, -104.0, 32.0), (0.0, -118.0, 44.0), (-20.0, -142.0, 36.0), (22.0, -140.0, 34.0)] {
                canvas.fill_circle(x + dx * s, y + dy * s, r * s, prop.color);
            }
            for (dx, dy, r) in [(-24.0, -152.0, 20.0), (6.0, -146.0, 22.0), (28.0, -142.0, 14.0)] {
                canvas.fill_circle(x + dx * s, y + dy * s, r * s, leaf_hi);
            }
        }
        PropKind::Bush => {
            canvas.fill_circle(x - 28.0 * s, y - 16.0 * s, 22.0 * s, prop.color);
            canvas.fill_circle(x, y - 24.0 * s, 28.0 * s, prop.color);
            canvas.fill_circle(x + 28.0 * s, y - 16.0 * s, 22.0 * s, prop.color);
            canvas.fill_circle(x - 14.0 * s, y - 22.0 * s, 5.0 * s, ColorRgba::rgb(255, 112, 148));
            canvas.fill_circle(x + 18.0 * s, y - 18.0 * s, 5.0 * s, ColorRgba::rgb(255, 212, 82));
        }
        PropKind::House => {
            canvas.fill_rect(x - 65.0 * s, y - 95.0 * s, x + 65.0 * s, y, ColorRgba::rgb(245, 228, 198));
            canvas.fill_polygon(
                &[
                    (x - 80.0 * s, y - 92.0 * s),
                    (x, y - 158.0 * s),
                    (x + 80.0 * s, y - 92.0 * s),
                ],
                prop.color,
            );
            canvas.fill_rect(x - 16.0 * s, y - 48.0 * s, x + 16.0 * s, y, ColorRgba::rgb(128, 78, 48));
            canvas.fill_rect(x - 50.0 * s, y - 72.0 * s, x - 24.0 * s, y - 46.0 * s, ColorRgba::rgb(154, 212, 248));
            canvas.fill_rect(x + 24.0 * s, y - 72.0 * s, x + 50.0 * s, y - 46.0 * s, ColorRgba::rgb(154, 212, 248));
        }
        PropKind::Hut => {
            // Mud/bamboo Indian village hut with warm interior lamp glow & straw roof ridges
            canvas.fill_oriented_rounded_rect(x, y - 52.0 * s, 132.0 * s, 106.0 * s, 6.0 * s, 0.0, outline);
            canvas.fill_oriented_rounded_rect(x, y - 52.0 * s, 128.0 * s, 102.0 * s, 5.0 * s, 0.0, ColorRgba::rgb(212, 178, 126));
            canvas.fill_rect(x - 62.0 * s, y - 102.0 * s, x + 62.0 * s, y - 82.0 * s, ColorRgba::rgba(112, 78, 42, 70));
            for bx in [-48.0, -28.0, 28.0, 48.0] {
                canvas.fill_rect(x + bx * s - 1.2, y - 102.0 * s, x + bx * s + 1.2, y, ColorRgba::rgba(146, 112, 68, 130));
            }
            // Dark arched doorway with warm interior glow
            canvas.fill_oriented_rounded_rect(x, y - 34.0 * s, 40.0 * s, 68.0 * s, 14.0 * s, 0.0, ColorRgba::rgb(68, 42, 26));
            canvas.fill_circle(x, y - 42.0 * s, 18.0 * s, ColorRgba::rgba(255, 198, 92, 68));
            // Thatched straw roof with ridge striations
            let roof_col = prop.color;
            canvas.fill_polygon(
                &[(x - 92.0 * s, y - 92.0 * s), (x, y - 174.0 * s), (x + 92.0 * s, y - 92.0 * s)],
                outline,
            );
            canvas.fill_polygon(
                &[(x - 88.0 * s, y - 94.0 * s), (x, y - 170.0 * s), (x + 88.0 * s, y - 94.0 * s)],
                roof_col,
            );
            for i in -4..=4 {
                let fx = x + i as f32 * 18.0 * s;
                canvas.fill_capsule(x, y - 166.0 * s, fx, y - 96.0 * s, 1.5 * s, darken(roof_col, 0.18));
            }
            canvas.fill_polygon(
                &[(x - 66.0 * s, y - 110.0 * s), (x, y - 170.0 * s), (x + 28.0 * s, y - 124.0 * s)],
                ColorRgba::rgba(255, 242, 180, 48),
            );
        }
        PropKind::Chulha => {
            // Warm firelight bounce glow on dirt ground!
            let flick = (time_sec * 14.0).sin() * 4.5 * s;
            canvas.fill_ellipse(x, y + 6.0 * s, 82.0 * s + flick, 18.0 * s, ColorRgba::rgba(255, 152, 42, 65));
            // Mud stove body with rim bevel
            canvas.fill_oriented_rounded_rect(x, y - 28.0 * s, 124.0 * s, 58.0 * s, 9.0 * s, 0.0, outline);
            canvas.fill_oriented_rounded_rect(x, y - 28.0 * s, 118.0 * s, 52.0 * s, 8.0 * s, 0.0, prop.color);
            canvas.fill_oriented_rounded_rect(x, y - 48.0 * s, 120.0 * s, 10.0 * s, 4.0 * s, 0.0, lighten(prop.color, 0.14));
            // Dark arched hearth
            canvas.fill_oriented_rounded_rect(x, y - 16.0 * s, 52.0 * s, 34.0 * s, 12.0 * s, 0.0, ColorRgba::rgb(42, 24, 18));
            // Crossed firewood logs
            canvas.fill_capsule(x - 22.0 * s, y - 3.0 * s, x + 22.0 * s, y - 9.0 * s, 4.2 * s, ColorRgba::rgb(96, 54, 30));
            canvas.fill_capsule(x - 20.0 * s, y - 10.0 * s, x + 20.0 * s, y - 2.0 * s, 3.8 * s, ColorRgba::rgb(78, 42, 24));
            // 3-layer flickering flame tongues
            canvas.fill_circle(x, y - 18.0 * s, 34.0 * s + flick * 0.5, ColorRgba::rgba(255, 150, 34, 82));
            canvas.fill_polygon(
                &[
                    (x - 18.0 * s, y - 4.0 * s),
                    (x - 8.0 * s, y - 32.0 * s - flick),
                    (x + 2.0 * s, y - 16.0 * s),
                    (x + 12.0 * s, y - 34.0 * s + flick * 0.6),
                    (x + 19.0 * s, y - 4.0 * s),
                ],
                ColorRgba::rgb(255, 102, 22),
            );
            canvas.fill_polygon(
                &[
                    (x - 10.0 * s, y - 4.0 * s),
                    (x, y - 25.0 * s + flick * 0.4),
                    (x + 10.0 * s, y - 4.0 * s),
                ],
                ColorRgba::rgb(255, 188, 36),
            );
            canvas.fill_circle(x + flick * 0.12, y - 10.0 * s, 7.5 * s, ColorRgba::rgb(255, 248, 178));
            // Terracotta handi with rim & specular shine
            let pot_col = ColorRgba::rgb(178, 86, 44);
            canvas.fill_ellipse(x, y - 70.0 * s, 39.0 * s + 2.0 * s, 26.0 * s + 2.0 * s, outline);
            canvas.fill_ellipse(x, y - 70.0 * s, 39.0 * s, 26.0 * s, darken(pot_col, 0.22));
            canvas.fill_ellipse(x - 3.0 * s, y - 73.0 * s, 34.0 * s, 22.0 * s, pot_col);
            canvas.fill_ellipse(x - 12.0 * s, y - 80.0 * s, 12.0 * s, 6.0 * s, ColorRgba::rgba(255, 214, 178, 72));
            canvas.fill_oriented_rounded_rect(x, y - 92.0 * s, 46.0 * s, 10.0 * s, 4.0 * s, 0.0, darken(pot_col, 0.18));
            draw_export_steam(canvas, x, y - 102.0 * s, s * 1.15, time_sec);
        }
        PropKind::ClayPot => {
            canvas.fill_ellipse(x, y - 24.0 * s, 34.0 * s + 2.0 * s, 24.0 * s + 2.0 * s, outline);
            canvas.fill_ellipse(x, y - 24.0 * s, 34.0 * s, 24.0 * s, prop.color);
            canvas.fill_ellipse(x - 10.0 * s, y - 30.0 * s, 12.0 * s, 6.0 * s, ColorRgba::rgba(255, 255, 255, 58));
            canvas.fill_oriented_rounded_rect(x, y - 44.0 * s, 44.0 * s, 10.0 * s, 4.0 * s, 0.0, darken(prop.color, 0.18));
            draw_export_steam(canvas, x, y - 52.0 * s, s * 0.85, time_sec + 0.4);
        }
        PropKind::Signboard => {
            // Bamboo poles
            for px in [-52.0, 52.0] {
                canvas.fill_oriented_rounded_rect(x + px * s, y - 105.0 * s, 10.0 * s, 210.0 * s, 4.0 * s, 0.0, outline);
                canvas.fill_oriented_rounded_rect(x + px * s, y - 105.0 * s, 7.0 * s, 206.0 * s, 3.0 * s, 0.0, ColorRgba::rgb(176, 142, 76));
            }
            // Wooden plank board
            canvas.fill_oriented_rounded_rect(x, y - 165.0 * s, 162.0 * s, 58.0 * s, 8.0 * s, 0.0, outline);
            canvas.fill_oriented_rounded_rect(x, y - 165.0 * s, 156.0 * s, 52.0 * s, 6.0 * s, 0.0, prop.color);
            canvas.fill_oriented_rounded_rect(x, y - 165.0 * s, 142.0 * s, 40.0 * s, 4.0 * s, 0.0, lighten(prop.color, 0.18));
            // Decorative painted signboard bars (leaves space for future custom title font)
            canvas.fill_capsule(x - 48.0 * s, y - 168.0 * s, x + 48.0 * s, y - 168.0 * s, 4.2 * s, ColorRgba::rgb(96, 48, 22));
            canvas.fill_capsule(x - 32.0 * s, y - 154.0 * s, x + 32.0 * s, y - 154.0 * s, 3.0 * s, ColorRgba::rgb(138, 72, 34));
        }
        PropKind::Balloon => {
            canvas.fill_capsule(x, y, x, y - 72.0 * s, 1.4 * s, outline);
            canvas.fill_ellipse(x, y - 96.0 * s, 22.0 * s, 27.0 * s, prop.color);
            canvas.fill_circle(x - 7.0 * s, y - 106.0 * s, 6.0 * s, ColorRgba::rgba(255, 255, 255, 110));
        }
        PropKind::Bench => {
            canvas.fill_rect(x - 54.0 * s, y - 28.0 * s, x + 54.0 * s, y - 20.0 * s, prop.color);
            canvas.fill_rect(x - 54.0 * s, y - 50.0 * s, x + 54.0 * s, y - 40.0 * s, prop.color);
            canvas.fill_rect(x - 42.0 * s, y - 48.0 * s, x - 36.0 * s, y, outline);
            canvas.fill_rect(x + 36.0 * s, y - 48.0 * s, x + 42.0 * s, y, outline);
        }
        PropKind::LampPost => {
            canvas.fill_rect(x - 4.0 * s, y - 155.0 * s, x + 4.0 * s, y, ColorRgba::rgb(52, 56, 66));
            canvas.fill_circle(x, y - 160.0 * s, 24.0 * s, ColorRgba::rgba(255, 232, 140, 80));
            canvas.fill_circle(x, y - 160.0 * s, 12.0 * s, ColorRgba::rgb(255, 242, 168));
        }
    }
}

fn darken(c: ColorRgba, amt: f32) -> ColorRgba {
    let k = (1.0 - amt).clamp(0.0, 1.0);
    ColorRgba::rgba((c.r as f32 * k) as u8, (c.g as f32 * k) as u8, (c.b as f32 * k) as u8, c.a)
}

fn lighten(c: ColorRgba, amt: f32) -> ColorRgba {
    let k = amt.clamp(0.0, 1.0);
    ColorRgba::rgba(
        (c.r as f32 + (255.0 - c.r as f32) * k) as u8,
        (c.g as f32 + (255.0 - c.g as f32) * k) as u8,
        (c.b as f32 + (255.0 - c.b as f32) * k) as u8,
        c.a,
    )
}

fn soft_ink(c: ColorRgba) -> ColorRgba {
    // Slightly warmer, softer studio ink instead of harsh pure black.
    ColorRgba::rgba(c.r.saturating_add(16), c.g.saturating_add(10), c.b.saturating_add(10), c.a)
}

fn limb_radii(bone_id: u32, width: f32) -> (f32, f32) {
    match bone_id {
        4 | 6 => (width * 0.56, width * 0.46), // Sleeves taper smoothly toward elbow
        5 | 7 => (width * 0.55, width * 0.43), // Forearms taper toward wrist
        8 | 10 => (width * 0.56, width * 0.44), // Thighs taper smoothly to knee
        9 | 11 => (width * 0.53, width * 0.40), // Shins match knee & taper to ankle
        13..=17 | 19..=23 => (width * 0.52, width * 0.40), // Fingers taper cleanly to tip
        _ => (width * 0.5, width * 0.5),
    }
}

fn draw_export_character(canvas: &mut Canvas, ch: &Character, view: &ExportView) {
    let world = solve_fk(ch);
    let eff_zoom = view.zoom * ch.scale;

    // Draw smooth rounded pelvis cap connecting hip & thighs seamlessly under the shirt.
    if let Some(hip_wt) = world.get(&1) {
        let pants = ch.sample_color("pants");
        let ink = soft_ink(ColorRgba::rgb(42, 34, 48));
        let base_stroke = (2.2 * eff_zoom).max(1.1);
        let (px, py) = view.to_px(hip_wt.transform_point(Vec2f::new(4.0, 0.0)));
        canvas.fill_oriented_rounded_rect(
            px,
            py,
            24.0 * eff_zoom + base_stroke * 1.9,
            60.0 * eff_zoom + base_stroke * 1.9,
            13.0 * eff_zoom,
            world_rot_with_flip(*hip_wt),
            ink,
        );
        canvas.fill_oriented_rounded_rect(
            px,
            py,
            24.0 * eff_zoom,
            60.0 * eff_zoom,
            11.0 * eff_zoom,
            world_rot_with_flip(*hip_wt),
            pants,
        );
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

    enum Entry<'a> {
        Single(DrawItem<'a>),
        LimbGroup(Vec<(u8, DrawItem<'a>)>),
    }

    let mut groups: [Vec<(u8, DrawItem<'_>)>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut group_z = [0_i32, 4, 1, 1];
    let mut entries: Vec<(i32, u8, Entry<'_>)> = Vec::new();

    for bone in &ch.bones {
        if let Some(wt) = world.get(&bone.id) {
            for att in &bone.attachments {
                let item = DrawItem {
                    bone_id: bone.id,
                    att,
                    bone_len: bone.length,
                    wt: *wt,
                };
                if let Some((gid, gz, prio)) = limb_group(bone.id, &att.kind) {
                    group_z[gid as usize] = gz;
                    groups[gid as usize].push((prio, item));
                } else {
                    let sub = if matches!(item.bone_id, 9 | 11) { 2 } else { 1 };
                    entries.push((att.z_order, sub, Entry::Single(item)));
                }
            }
        }
    }

    for (gid, grp) in groups.into_iter().enumerate() {
        if !grp.is_empty() {
            entries.push((group_z[gid], 0, Entry::LimbGroup(grp)));
        }
    }
    entries.sort_by_key(|(z, sub, _)| (*z, *sub));

    for (_, _, entry) in entries {
        match entry {
            Entry::Single(item) => {
                match &item.att.kind {
                    ShapeKind::Head { radius } => {
                        draw_export_head(
                            canvas,
                            item.wt,
                            item.att.offset,
                            *radius,
                            item.att.fill,
                            soft_ink(item.att.stroke),
                            ch,
                            view,
                            eff_zoom,
                        );
                    }
                    _ if item.att.name == "Shirt" => {
                        draw_export_smooth_torso(
                            canvas,
                            item.wt,
                            item.att.fill,
                            soft_ink(item.att.stroke),
                            ch.outfit,
                            view,
                            eff_zoom,
                        );
                    }
                    _ if item.att.name.starts_with("Shoe") => {
                        draw_export_shoe(canvas, item.wt, item.att.offset, item.att.fill, soft_ink(item.att.stroke), view, eff_zoom);
                    }
                    _ => {
                        draw_export_att_outline(canvas, item.bone_id, item.att, item.bone_len, item.wt, view, eff_zoom);
                        draw_export_att_fill(canvas, item.bone_id, item.att, item.bone_len, item.wt, view, eff_zoom);
                    }
                }
            }
            Entry::LimbGroup(mut items) => {
                items.sort_by_key(|(p, _)| *p);
                for (_, item) in &items {
                    draw_export_att_outline(canvas, item.bone_id, item.att, item.bone_len, item.wt, view, eff_zoom);
                }
                for (_, item) in &items {
                    draw_export_att_fill(canvas, item.bone_id, item.att, item.bone_len, item.wt, view, eff_zoom);
                }
            }
        }
    }
}

fn draw_export_smooth_torso(
    canvas: &mut Canvas,
    wt: WorldTransform,
    fill: ColorRgba,
    ink: ColorRgba,
    outfit: OutfitKind,
    view: &ExportView,
    eff_zoom: f32,
) {
    // Organic pear/bean tapered cartoon torso with rounded shoulders & subtle cel shading!
    let base_stroke = (2.3 * eff_zoom).max(1.1);
    let (bx, by) = view.to_px(wt.transform_point(Vec2f::new(26.0, 0.0)));
    let (tx, ty) = view.to_px(wt.transform_point(Vec2f::new(66.0, 0.0)));
    let r_bot = 36.0 * eff_zoom;
    let r_top = 34.0 * eff_zoom;

    // Outer smooth silhouette
    canvas.fill_tapered_capsule(bx, by, r_bot + base_stroke, tx, ty, r_top + base_stroke, ink);
    // Main shirt fill
    canvas.fill_tapered_capsule(bx, by, r_bot, tx, ty, r_top, fill);

    // Subtle right/bottom cel shadow for soft 3D cartoon volume
    let (sbx, sby) = view.to_px(wt.transform_point(Vec2f::new(24.0, 9.0)));
    let (stx, sty) = view.to_px(wt.transform_point(Vec2f::new(62.0, 8.0)));
    canvas.fill_tapered_capsule(sbx, sby, r_bot * 0.66, stx, sty, r_top * 0.62, darken(fill, 0.14));

    // Re-overlay main left-side lit area so shadow only kisses the lower-right curve
    let (lbx, lby) = view.to_px(wt.transform_point(Vec2f::new(29.0, -4.0)));
    let (ltx, lty) = view.to_px(wt.transform_point(Vec2f::new(68.0, -3.5)));
    canvas.fill_tapered_capsule(lbx, lby, r_bot * 0.78, ltx, lty, r_top * 0.78, fill);

    // Traditional Indian outfit details!
    match outfit {
        OutfitKind::Casual => {}
        OutfitKind::KurtaDhoti => {
            // Flowing flared kurta hem + vertical cloth folds + gold buttons!
            let (hx, hy) = view.to_px(wt.transform_point(Vec2f::new(4.0, 0.0)));
            canvas.fill_oriented_rounded_rect(hx, hy, 28.0 * eff_zoom + base_stroke * 1.4, 76.0 * eff_zoom + base_stroke * 1.4, 10.0 * eff_zoom, world_rot_with_flip(wt), ink);
            canvas.fill_oriented_rounded_rect(hx, hy, 26.0 * eff_zoom, 74.0 * eff_zoom, 9.0 * eff_zoom, world_rot_with_flip(wt), fill);
            // Subtle fabric fold shadows
            for fy in [-18.0_f32, 18.0] {
                let (fa, fb) = view.to_px(wt.transform_point(Vec2f::new(50.0, fy)));
                let (fc, fd) = view.to_px(wt.transform_point(Vec2f::new(-4.0, fy * 1.15)));
                canvas.fill_capsule(fa, fb, fc, fd, 1.8 * eff_zoom, darken(fill, 0.16));
            }
            // Placket + 3 gold buttons
            let (p0x, p0y) = view.to_px(wt.transform_point(Vec2f::new(92.0, 0.0)));
            let (p1x, p1y) = view.to_px(wt.transform_point(Vec2f::new(48.0, 0.0)));
            canvas.fill_capsule(p0x, p0y, p1x, p1y, 3.2 * eff_zoom, lighten(fill, 0.25));
            for bx in [80.0_f32, 68.0, 56.0] {
                let (bpx, bpy) = view.to_px(wt.transform_point(Vec2f::new(bx, 0.0)));
                canvas.fill_circle(bpx, bpy, 2.3 * eff_zoom, ColorRgba::rgb(248, 214, 96));
            }
        }
        OutfitKind::Saree => {
            // Flowing saree skirt + vertical pleats + gold zari border + curved pallu drape + necklace!
            let (sx, sy) = view.to_px(wt.transform_point(Vec2f::new(4.0, 0.0)));
            canvas.fill_oriented_rounded_rect(sx, sy, 28.0 * eff_zoom + base_stroke * 1.4, 76.0 * eff_zoom + base_stroke * 1.4, 9.0 * eff_zoom, world_rot_with_flip(wt), ink);
            canvas.fill_oriented_rounded_rect(sx, sy, 26.0 * eff_zoom, 74.0 * eff_zoom, 8.0 * eff_zoom, world_rot_with_flip(wt), fill);
            // Gold zari border along waist hem
            let (zx, zy) = view.to_px(wt.transform_point(Vec2f::new(-5.0, 0.0)));
            canvas.fill_oriented_rounded_rect(zx, zy, 6.0 * eff_zoom, 72.0 * eff_zoom, 2.5 * eff_zoom, world_rot_with_flip(wt), ColorRgba::rgb(252, 206, 72));
            // Draped diagonal pallu with rich double zari trim
            let (ax, ay) = view.to_px(wt.transform_point(Vec2f::new(82.0, -22.0)));
            let (bx2, by2) = view.to_px(wt.transform_point(Vec2f::new(16.0, 27.0)));
            canvas.fill_capsule(ax, ay, bx2, by2, 14.5 * eff_zoom, ColorRgba::rgb(252, 206, 76));
            canvas.fill_capsule(ax, ay, bx2, by2, 10.5 * eff_zoom, darken(fill, 0.08));
            canvas.fill_capsule(ax, ay, bx2, by2, 2.0 * eff_zoom, ColorRgba::rgba(255, 232, 148, 175));
            // Gold necklace at neckline
            for a in [-0.7_f32, -0.35, 0.0, 0.35, 0.7] {
                let (nx, ny) = view.to_px(wt.transform_point(Vec2f::new(88.0 - a.abs() * 6.0, a * 20.0)));
                canvas.fill_circle(nx, ny, 2.6 * eff_zoom, ColorRgba::rgb(252, 208, 72));
            }
        }
        OutfitKind::ElderShawl => {
            // Draped village shawl/gamcha across shoulder
            let (ax, ay) = view.to_px(wt.transform_point(Vec2f::new(82.0, -22.0)));
            let (bx2, by2) = view.to_px(wt.transform_point(Vec2f::new(18.0, 22.0)));
            canvas.fill_capsule(ax, ay, bx2, by2, 12.0 * eff_zoom + 1.4 * eff_zoom, ink);
            canvas.fill_capsule(ax, ay, bx2, by2, 12.0 * eff_zoom, ColorRgba::rgb(172, 118, 178));
            canvas.fill_capsule(ax, ay, bx2, by2, 3.0 * eff_zoom, ColorRgba::rgba(255, 232, 168, 180));
        }
    }

    // Soft top-left highlight sheen
    let (hx, hy) = view.to_px(wt.transform_point(Vec2f::new(68.0, -14.0)));
    canvas.fill_ellipse(hx, hy, 11.0 * eff_zoom, 7.0 * eff_zoom, ColorRgba::rgba(255, 255, 255, 38));

    // Crisp cream collar trim at the neck base
    let (cx, cy) = view.to_px(wt.transform_point(Vec2f::new(94.0, 0.0)));
    canvas.fill_ellipse(cx, cy, 17.0 * eff_zoom, 8.0 * eff_zoom, lighten(fill, 0.55));
}

fn draw_export_shoe(
    canvas: &mut Canvas,
    wt: WorldTransform,
    offset: Vec2f,
    fill: ColorRgba,
    ink: ColorRgba,
    view: &ExportView,
    eff_zoom: f32,
) {
    let base_stroke = (2.1 * eff_zoom).max(1.0);
    let (cx, cy) = view.to_px(wt.transform_point(offset));
    let rot = world_rot_with_flip(wt);

    // Outer outline
    canvas.fill_oriented_rounded_rect(
        cx,
        cy,
        (19.0 + base_stroke * 1.9 / eff_zoom) * eff_zoom,
        (38.0 + base_stroke * 1.9 / eff_zoom) * eff_zoom,
        (9.5 + base_stroke * 0.9 / eff_zoom) * eff_zoom,
        rot,
        ink,
    );
    // Main shoe color
    canvas.fill_oriented_rounded_rect(cx, cy, 19.0 * eff_zoom, 38.0 * eff_zoom, 9.0 * eff_zoom, rot, fill);

    // Crisp white sole stripe along bottom of shoe
    let (sx, sy) = view.to_px(wt.transform_point(Vec2f::new(offset.x + 6.5, offset.y)));
    canvas.fill_oriented_rounded_rect(
        sx,
        sy,
        5.2 * eff_zoom,
        35.0 * eff_zoom,
        2.6 * eff_zoom,
        rot,
        ColorRgba::rgb(248, 248, 250),
    );

    // Tiny glossy toe highlight
    let (hx, hy) = view.to_px(wt.transform_point(Vec2f::new(offset.x - 3.5, offset.y + 8.0)));
    canvas.fill_circle(hx, hy, 3.6 * eff_zoom, ColorRgba::rgba(255, 255, 255, 115));
}

fn world_rot_with_flip(wt: WorldTransform) -> f32 {
    if wt.flip_x {
        std::f32::consts::PI - wt.rotation
    } else {
        wt.rotation
    }
}

fn draw_export_att_outline(
    canvas: &mut Canvas,
    bone_id: u32,
    att: &Attachment,
    bone_len: f32,
    wt: WorldTransform,
    view: &ExportView,
    eff_zoom: f32,
) {
    let base_stroke = (2.3 * eff_zoom).max(1.1);
    let ink = soft_ink(att.stroke);
    match &att.kind {
        ShapeKind::Capsule { width } => {
            let (ax, ay) = view.to_px(wt.transform_point(att.offset));
            let (bx, by) = view.to_px(wt.transform_point(Vec2f::new(att.offset.x + bone_len, att.offset.y)));
            let (r1, r2) = limb_radii(bone_id, *width);
            let border = (base_stroke * (width / 16.0).clamp(0.65, 1.0)).max(1.0);
            canvas.fill_tapered_capsule(ax, ay, r1 * eff_zoom + border, bx, by, r2 * eff_zoom + border, ink);
        }
        ShapeKind::RoundedRect { width, height, radius } => {
            let (cx, cy) = view.to_px(wt.transform_point(att.offset));
            canvas.fill_oriented_rounded_rect(
                cx,
                cy,
                (width + base_stroke * 1.9 / eff_zoom) * eff_zoom,
                (height + base_stroke * 1.9 / eff_zoom) * eff_zoom,
                (radius + base_stroke * 0.9 / eff_zoom) * eff_zoom,
                world_rot_with_flip(wt),
                ink,
            );
        }
        ShapeKind::Circle { radius } => {
            let (cx, cy) = view.to_px(wt.transform_point(att.offset));
            canvas.fill_circle(cx, cy, radius * eff_zoom + base_stroke, ink);
        }
        ShapeKind::Head { .. } => {}
    }
}

fn draw_export_att_fill(
    canvas: &mut Canvas,
    bone_id: u32,
    att: &Attachment,
    bone_len: f32,
    wt: WorldTransform,
    view: &ExportView,
    eff_zoom: f32,
) {
    match &att.kind {
        ShapeKind::Capsule { width } => {
            let (ax, ay) = view.to_px(wt.transform_point(att.offset));
            let (bx, by) = view.to_px(wt.transform_point(Vec2f::new(att.offset.x + bone_len, att.offset.y)));
            let (r1, r2) = limb_radii(bone_id, *width);
            canvas.fill_tapered_capsule(ax, ay, r1 * eff_zoom, bx, by, r2 * eff_zoom, att.fill);
        }
        ShapeKind::RoundedRect { width, height, radius } => {
            let (cx, cy) = view.to_px(wt.transform_point(att.offset));
            canvas.fill_oriented_rounded_rect(
                cx,
                cy,
                width * eff_zoom,
                height * eff_zoom,
                radius * eff_zoom,
                world_rot_with_flip(wt),
                att.fill,
            );
        }
        ShapeKind::Circle { radius } => {
            let (cx, cy) = view.to_px(wt.transform_point(att.offset));
            canvas.fill_circle(cx, cy, radius * eff_zoom, att.fill);
        }
        ShapeKind::Head { .. } => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_export_head(
    canvas: &mut Canvas,
    wt: WorldTransform,
    offset: Vec2f,
    radius: f32,
    skin: ColorRgba,
    stroke_color: ColorRgba,
    ch: &Character,
    view: &ExportView,
    eff_zoom: f32,
) {
    let r = radius * eff_zoom;
    let base_stroke = (2.4 * eff_zoom).max(1.2);
    let hp = |up: f32, right: f32| view.to_px(wt.transform_point(Vec2f::new(offset.x + up, offset.y + right)));

    // Ponytail / traditional bun behind head
    if ch.hair_style == HairStyle::Ponytail {
        let (px, py) = hp(10.0, -radius * 1.15);
        canvas.fill_circle(px, py, r * 0.42 + base_stroke, stroke_color);
        canvas.fill_circle(px, py, r * 0.42, ch.hair_color);
    } else if ch.hair_style == HairStyle::Bun {
        let (px, py) = hp(24.0, -radius * 1.02);
        canvas.fill_circle(px, py, r * 0.34 + base_stroke, stroke_color);
        canvas.fill_circle(px, py, r * 0.34, ch.hair_color);
    }

    // Ears
    let (elx, ely) = hp(-2.0, -radius * 0.96);
    let (erx, ery) = hp(-2.0, radius * 0.96);
    canvas.fill_circle(elx, ely, r * 0.22 + base_stroke, stroke_color);
    canvas.fill_circle(elx, ely, r * 0.22, skin);
    canvas.fill_circle(erx, ery, r * 0.22 + base_stroke, stroke_color);
    canvas.fill_circle(erx, ery, r * 0.22, skin);

    // Main layered sculpted oval head with warm cel shading & jawline taper!
    let (cx, cy) = hp(0.0, 0.0);
    let rx = r * 1.05;
    let ry = r * 0.96;
    canvas.fill_ellipse(cx, cy, ry + base_stroke, rx + base_stroke, stroke_color);
    canvas.fill_ellipse(cx, cy, ry, rx, darken(skin, 0.11));
    let (lcx, lcy) = hp(radius * 0.06, -radius * 0.05);
    canvas.fill_ellipse(lcx, lcy, ry * 0.90, rx * 0.90, skin);
    // Warm sunlit highlight on forehead/temple
    let (fhx, fhy) = hp(radius * 0.36, -radius * 0.28);
    canvas.fill_ellipse(fhx, fhy, r * 0.26, r * 0.13, ColorRgba::rgba(255, 242, 224, 48));

    // Hair styles (cleanly above eyebrows/eyes)
    match ch.hair_style {
        HairStyle::ShortCap | HairStyle::Ponytail | HairStyle::Bun => {
            let pts: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    let a = -1.18 + t * 2.36;
                    let rad = radius * 1.04;
                    hp(rad * a.cos() + 10.0, rad * a.sin())
                })
                .collect();
            canvas.fill_polygon(&pts, ch.hair_color);
        }
        HairStyle::Spiky => {
            // Solid upper hair dome (stays cleanly above eyes & eyebrows)
            let dome: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    let a = -1.18 + t * 2.36;
                    let rad = radius * 1.04;
                    hp(rad * a.cos() + 10.0, rad * a.sin())
                })
                .collect();
            canvas.fill_polygon(&dome, ch.hair_color);

            // Cute smooth spikes on top of the dome
            let spikes: [(f32, f32, f32); 3] = [
                (-radius * 0.45, radius * 1.28, -radius * 0.15),
                (-radius * 0.10, radius * 1.42, radius * 0.22),
                (radius * 0.22, radius * 1.26, radius * 0.56),
            ];
            for (b0, tip_h, b1) in spikes {
                let mid = (b0 + b1) * 0.5;
                canvas.fill_polygon(
                    &[hp(radius * 0.72, b0), hp(tip_h, mid), hp(radius * 0.72, b1)],
                    ch.hair_color,
                );
            }
        }
        HairStyle::Curly => {
            let dome: Vec<(f32, f32)> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14.0;
                    let a = -1.12 + t * 2.24;
                    let rad = radius * 0.96;
                    hp(rad * a.cos() + 12.0, rad * a.sin())
                })
                .collect();
            canvas.fill_polygon(&dome, ch.hair_color);
            for a in [-0.95_f32, -0.48, 0.0, 0.48, 0.95] {
                let (px, py) = hp(radius * 0.94 * a.cos() + 8.0, radius * 0.94 * a.sin());
                canvas.fill_circle(px, py, r * 0.28, ch.hair_color);
            }
        }
        HairStyle::Cap => {
            let dome: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    let a = -1.22 + t * 2.44;
                    let rad = radius * 1.07;
                    hp(rad * a.cos() + 12.0, rad * a.sin())
                })
                .collect();
            canvas.fill_polygon(&dome, ch.hair_color);
            let (bx, by) = hp(radius * 0.44, radius * 0.55);
            canvas.fill_oriented_rounded_rect(
                bx,
                by,
                14.0 * eff_zoom,
                radius * 1.02 * eff_zoom,
                6.0 * eff_zoom,
                world_rot_with_flip(wt),
                ch.hair_color,
            );
        }
    }

    // Expressive eyebrows driven by `Expression`
    let brow_up = radius * 0.40;
    let eye_spread = radius * 0.34;
    let brow_thick = (1.6 * eff_zoom).max(0.9);
    let (brow_dy, inner_tilt) = match ch.expression {
        Expression::Normal => (0.0, 0.0),
        Expression::Happy => (2.0, 1.8),
        Expression::Surprised => (6.5, 2.5),
        Expression::Angry => (-3.5, -4.5),
        Expression::Sad => (1.5, 4.0),
    };
    for sign in [-1.0_f32, 1.0] {
        let (ax, ay) = hp(brow_up + brow_dy + sign * inner_tilt, sign * eye_spread - 7.5);
        let (bx, by) = hp(brow_up + brow_dy - sign * inner_tilt, sign * eye_spread + 7.5);
        canvas.fill_capsule(ax, ay, bx, by, brow_thick, stroke_color);
    }

    // Optional bindi between eyebrows
    if ch.has_bindi {
        let (bdx, bdy) = hp(radius * 0.30, 0.0);
        canvas.fill_circle(bdx, bdy, (3.2 * eff_zoom).max(1.8), ColorRgba::rgb(208, 36, 46));
    }

    // Expressive almond eyes with colored iris, double highlights & female eyelashes
    let eye_up = radius * 0.13;
    if ch.blinking {
        for sign in [-1.0_f32, 1.0] {
            let (ax, ay) = hp(eye_up, sign * eye_spread - 9.0);
            let (bx, by) = hp(eye_up - 2.0, sign * eye_spread + 9.0);
            canvas.fill_capsule(ax, ay, bx, by, (1.8 * eff_zoom).max(1.0), stroke_color);
        }
    } else {
        let ew = r * if ch.expression == Expression::Surprised { 0.22 } else { 0.19 };
        let eh = r * if ch.expression == Expression::Surprised { 0.25 } else { 0.20 };
        let iris_col = ColorRgba::rgb(78, 46, 28);
        for sign in [-1.0_f32, 1.0] {
            let (ex, ey) = hp(eye_up, sign * eye_spread);
            canvas.fill_ellipse(ex, ey, ew + (1.4 * eff_zoom).max(0.8), eh + (1.4 * eff_zoom).max(0.8), stroke_color);
            canvas.fill_ellipse(ex, ey, ew, eh, ColorRgba::rgb(255, 255, 255));
            // Colored iris + deep pupil + crisp double specular highlight
            let (ix, iy) = hp(eye_up - 1.2, sign * eye_spread + 1.5);
            canvas.fill_circle(ix, iy, ew * 0.62, iris_col);
            canvas.fill_circle(ix, iy, ew * 0.38, ColorRgba::rgb(24, 18, 28));
            let (h1x, h1y) = hp(eye_up + 2.8, sign * eye_spread + 3.6);
            let (h2x, h2y) = hp(eye_up - 2.5, sign * eye_spread - 1.5);
            canvas.fill_circle(h1x, h1y, ew * 0.22, ColorRgba::rgb(255, 255, 255));
            canvas.fill_circle(h2x, h2y, ew * 0.11, ColorRgba::rgba(255, 255, 255, 200));
            // Upper eyelid lash arc (extra wing for saree/ponytail characters)
            let (lx0, ly0) = hp(eye_up + eh * 0.72 / eff_zoom, sign * eye_spread - ew * 0.85 / eff_zoom);
            let (lx1, ly1) = hp(eye_up + eh * 0.82 / eff_zoom, sign * eye_spread + ew * 0.85 / eff_zoom);
            let lash_w = if ch.has_bindi || ch.hair_style == HairStyle::Ponytail { 2.4 } else { 1.5 } * eff_zoom;
            canvas.fill_capsule(lx0, ly0, lx1, ly1, lash_w.max(0.9), stroke_color);
        }
    }

    // Soft sculpted curved nose + subtle cheek blush
    let blush = ColorRgba::rgba(245, 118, 118, 92);
    let (blx, bly) = hp(-radius * 0.12, -radius * 0.54);
    let (brx, bry) = hp(-radius * 0.12, radius * 0.54);
    canvas.fill_ellipse(blx, bly, r * 0.16, r * 0.09, blush);
    canvas.fill_ellipse(brx, bry, r * 0.16, r * 0.09, blush);
    let (nx0, ny0) = hp(radius * 0.02, -1.5);
    let (nx1, ny1) = hp(-radius * 0.12, 2.5);
    canvas.fill_capsule(nx0, ny0, nx1, ny1, (2.1 * eff_zoom).max(1.1), darken(skin, 0.24));
    let (ntx, nty) = hp(-radius * 0.11, 0.0);
    canvas.fill_ellipse(ntx, nty, r * 0.09, r * 0.06, darken(skin, 0.16));

    // Optional beard along lower chin
    if ch.has_beard {
        let (bdx, bdy) = hp(-radius * 0.68, 0.0);
        canvas.fill_ellipse(bdx, bdy, r * 0.58, r * 0.34, ch.hair_color);
        let (bdlx, bdly) = hp(-radius * 0.45, -radius * 0.52);
        let (bdrx, bdry) = hp(-radius * 0.45, radius * 0.52);
        canvas.fill_circle(bdlx, bdly, r * 0.22, ch.hair_color);
        canvas.fill_circle(bdrx, bdry, r * 0.22, ch.hair_color);
    }

    // Optional curved Indian mustache
    if ch.has_mustache {
        let (mx0, my0) = hp(-radius * 0.20, 0.0);
        let (mlx, mly) = hp(-radius * 0.26, -13.0);
        let (mrx, mry) = hp(-radius * 0.26, 13.0);
        canvas.fill_capsule(mx0, my0, mlx, mly, (3.6 * eff_zoom).max(1.8), ch.hair_color);
        canvas.fill_capsule(mx0, my0, mrx, mry, (3.6 * eff_zoom).max(1.8), ch.hair_color);
    }

    // Mouth visemes
    let m_fill = ColorRgba::rgb(168, 52, 62);
    let m_up = -radius * 0.42;
    let m_thick = (1.5 * eff_zoom).max(0.9);
    match ch.mouth_shape {
        MouthShape::Closed => {
            let (a, b) = hp(m_up, -12.0);
            let (c, d) = hp(m_up, 12.0);
            canvas.fill_capsule(a, b, c, d, m_thick, stroke_color);
        }
        MouthShape::Smile => {
            let segs = 8;
            for i in 0..segs {
                let t0 = (i as f32 / segs as f32) * 2.0 - 1.0;
                let t1 = ((i + 1) as f32 / segs as f32) * 2.0 - 1.0;
                let (ax, ay) = hp(m_up + t0 * t0 * 7.0 - 3.0, t0 * 14.0);
                let (bx, by) = hp(m_up + t1 * t1 * 7.0 - 3.0, t1 * 14.0);
                canvas.fill_capsule(ax, ay, bx, by, m_thick, stroke_color);
            }
        }
        MouthShape::Small => {
            let (mx, my) = hp(m_up, 0.0);
            canvas.fill_circle(mx, my, r * 0.11 + m_thick, stroke_color);
            canvas.fill_circle(mx, my, r * 0.11, m_fill);
        }
        MouthShape::Open => {
            let (mx, my) = hp(m_up, 0.0);
            let rot = world_rot_with_flip(wt);
            // Rich open mouth: dark interior + crisp white upper teeth + cute pink tongue!
            canvas.fill_oriented_rounded_rect(mx, my, (19.0 + 3.0) * eff_zoom, (24.0 + 3.0) * eff_zoom, 10.0 * eff_zoom, rot, stroke_color);
            canvas.fill_oriented_rounded_rect(mx, my, 19.0 * eff_zoom, 24.0 * eff_zoom, 9.0 * eff_zoom, rot, ColorRgba::rgb(112, 32, 42));
            let (tx, ty) = hp(m_up + 5.8, 0.0);
            canvas.fill_oriented_rounded_rect(tx, ty, 5.2 * eff_zoom, 18.0 * eff_zoom, 2.2 * eff_zoom, rot, ColorRgba::rgb(252, 250, 246));
            let (tgx, tgy) = hp(m_up - 5.2, 0.0);
            canvas.fill_ellipse(tgx, tgy, 8.0 * eff_zoom, 4.6 * eff_zoom, ColorRgba::rgb(232, 102, 114));
        }
        MouthShape::Wide => {
            let (mx, my) = hp(m_up, 0.0);
            let rot = world_rot_with_flip(wt);
            canvas.fill_oriented_rounded_rect(mx, my, (13.0 + 3.0) * eff_zoom, (32.0 + 3.0) * eff_zoom, 7.0 * eff_zoom, rot, stroke_color);
            canvas.fill_oriented_rounded_rect(mx, my, 13.0 * eff_zoom, 32.0 * eff_zoom, 6.0 * eff_zoom, rot, ColorRgba::rgb(112, 32, 42));
            let (tx, ty) = hp(m_up + 3.2, 0.0);
            canvas.fill_oriented_rounded_rect(tx, ty, 4.8 * eff_zoom, 26.0 * eff_zoom, 2.0 * eff_zoom, rot, ColorRgba::rgb(252, 250, 246));
        }
        MouthShape::Round => {
            let (mx, my) = hp(m_up, 0.0);
            canvas.fill_circle(mx, my, r * 0.17 + m_thick, stroke_color);
            canvas.fill_circle(mx, my, r * 0.17, ColorRgba::rgb(112, 32, 42));
            let (tgx, tgy) = hp(m_up - 4.0, 0.0);
            canvas.fill_ellipse(tgx, tgy, r * 0.11, r * 0.07, ColorRgba::rgb(232, 102, 114));
        }
    }
}

/// Evaluates per-character animation clips onto all matching characters in `scene` at time `t`.
pub fn apply_character_clips(
    scene: &mut Scene,
    character_clips: &BTreeMap<u32, AnimationClip>,
    time: f32,
) {
    for ch in &mut scene.characters {
        if let Some(clip) = character_clips.get(&ch.id) {
            clip.sample_into(time, ch);
        }
    }
}

/// Renders a single-clip animation straight to `.mp4` (backwards-compatible wrapper around `export_mp4_multi`).
pub fn export_mp4(
    scene: &Scene,
    clip: &AnimationClip,
    output_path: &Path,
    config: &ExportConfig,
) -> Result<usize, String> {
    let mut clips = BTreeMap::new();
    if let Some(first) = scene.characters.first() {
        clips.insert(first.id, clip.clone());
    }
    export_mp4_multi(
        scene,
        &clips,
        clip.duration,
        clip.audio_path.as_deref(),
        output_path,
        config,
    )
}

/// Renders a scene with independent per-character animation clips (keyed by `character_id`)
/// straight to an `.mp4` video via `ffmpeg` (H.264 `yuv420p`).
pub fn export_mp4_multi(
    scene: &Scene,
    character_clips: &BTreeMap<u32, AnimationClip>,
    duration: f32,
    audio_path: Option<&str>,
    output_path: &Path,
    config: &ExportConfig,
) -> Result<usize, String> {
    let w = config.width.max(160) & !1;
    let h = config.height.max(160) & !1;
    let fps = config.fps.clamp(1, 60);
    let total_frames = ((duration.max(0.2) * fps as f32).ceil() as usize).max(1);

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-vcodec",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{w}x{h}"),
        "-r",
        &fps.to_string(),
        "-i",
        "-",
    ]);

    let has_audio = audio_path
        .map(|p| !p.trim().is_empty() && Path::new(p.trim()).exists())
        .unwrap_or(false);

    if has_audio {
        if let Some(audio) = audio_path {
            cmd.args(["-i", audio.trim(), "-c:a", "aac", "-shortest"]);
        }
    }

    cmd.args([
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-preset",
        "veryfast",
        "-crf",
        "20",
        "-movflags",
        "+faststart",
    ]);
    cmd.arg(output_path);

    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start ffmpeg: {e}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Could not open ffmpeg stdin".to_string())?;

    let mut cache = ImageCache::default();
    let mut frame_scene = scene.clone();
    for frame_idx in 0..total_frames {
        let t = frame_idx as f32 / fps as f32;
        apply_character_clips(&mut frame_scene, character_clips, t);
        let rgba = render_frame_rgba_cached(&frame_scene, w, h, t, &mut cache);
        stdin
            .write_all(&rgba)
            .map_err(|e| format!("Failed writing frame {frame_idx} to ffmpeg: {e}"))?;
    }

    drop(stdin);
    let out = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for ffmpeg: {e}"))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("ffmpeg failed: {}", err.lines().last().unwrap_or("unknown error")));
    }

    Ok(total_frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{Easing, Keyframe};
    use crate::model::{demo_scene, preset_meera};

    #[test]
    fn headless_renderer_produces_non_blank_frame() {
        let scene = demo_scene();
        let buf = render_frame_rgba(&scene, 320, 180);
        assert_eq!(buf.len(), 320 * 180 * 4);
        let unique_samples: std::collections::HashSet<(u8, u8, u8)> = buf
            .chunks_exact(4 * 37)
            .map(|c| (c[0], c[1], c[2]))
            .collect();
        assert!(unique_samples.len() > 8, "Rendered frame looks too flat/blank");
    }

    #[test]
    fn multi_character_clips_animate_independently() {
        let mut scene = demo_scene();
        let meera = preset_meera(2, Vec2f::new(140.0, 45.0));
        scene.characters.push(meera);

        // Clip 1 bends character 1's elbow R to -1.2 at t=1.0
        let mut clip1 = AnimationClip::new("Char1", 1.0);
        let mut c1_a = scene.characters[0].clone();
        c1_a.reset_pose();
        let mut c1_b = c1_a.clone();
        c1_b.bone_mut(7).unwrap().set_rotation_clamped(-1.2);
        clip1.upsert_keyframe(Keyframe::capture(&c1_a, 0.0, Easing::Linear));
        clip1.upsert_keyframe(Keyframe::capture(&c1_b, 1.0, Easing::Linear));

        // Clip 2 bends character 2's elbow L to +1.4 and switches mouth to Round at t=1.0
        let mut clip2 = AnimationClip::new("Char2", 1.0);
        let mut c2_a = scene.characters[1].clone();
        c2_a.reset_pose();
        let mut c2_b = c2_a.clone();
        c2_b.bone_mut(5).unwrap().set_rotation_clamped(1.4);
        c2_b.mouth_shape = MouthShape::Round;
        clip2.upsert_keyframe(Keyframe::capture(&c2_a, 0.0, Easing::Linear));
        clip2.upsert_keyframe(Keyframe::capture(&c2_b, 1.0, Easing::Linear));

        let mut clips = BTreeMap::new();
        clips.insert(1, clip1);
        clips.insert(2, clip2);

        apply_character_clips(&mut scene, &clips, 1.0);

        assert!((scene.characters[0].bone(7).unwrap().local.rotation - (-1.2)).abs() < 1e-4);
        assert!((scene.characters[1].bone(5).unwrap().local.rotation - 1.4).abs() < 1e-4);
        assert_eq!(scene.characters[1].mouth_shape, MouthShape::Round);
        // Character 1's elbow L must remain untouched by character 2's clip
        assert!((scene.characters[0].bone(5).unwrap().local.rotation - 0.15).abs() < 1e-4);
    }

    #[test]
    fn empty_character_scene_renders_and_applies_clips_safely() {
        let mut scene = crate::model::blank_scene();
        scene.characters.clear();
        let clips = BTreeMap::new();
        apply_character_clips(&mut scene, &clips, 0.5);
        let buf = render_frame_rgba(&scene, 160, 90);
        assert_eq!(buf.len(), 160 * 90 * 4);
    }
}
