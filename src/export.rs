use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::anim::AnimationClip;
use crate::draw_list::{build_scene_draw_list_with_sizes, resolve_sprite_corners, DrawCmd, DrawViewport};
use crate::model::{ColorRgba, Scene, Vec2f};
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

/// Fast pure-Rust anti-aliased RGBA pixel rasterizer for `Vec<DrawCmd>`.
/// Designed to be allocated once per worker thread and reused across all frames.
pub(crate) struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Canvas {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    pub(crate) fn clear(&mut self) {
        self.pixels.fill(0);
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.pixels
    }

    pub(crate) fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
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

    fn fill_vertical_gradient(&mut self, top: ColorRgba, bottom: ColorRgba) {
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

    fn fill_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: ColorRgba) {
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

    fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: ColorRgba) {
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
                    self.blend_px(x, y, color, (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, thickness: f32, color: ColorRgba) {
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
                    self.blend_px(x, y, color, (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    fn fill_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: ColorRgba) {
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
                let d = ((nx * nx + ny * ny).sqrt() - 1.0) * rx.min(ry);
                if d < 1.0 {
                    self.blend_px(x, y, color, (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    fn fill_tapered_capsule(&mut self, ax: f32, ay: f32, r1: f32, bx: f32, by: f32, r2: f32, color: ColorRgba) {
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
            let pay = y as f32 + 0.5 - ay;
            for x in min_x..=max_x {
                let pax = x as f32 + 0.5 - ax;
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
                    self.blend_px(x, y, color, (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    fn fill_capsule(&mut self, ax: f32, ay: f32, bx: f32, by: f32, radius: f32, color: ColorRgba) {
        self.fill_tapered_capsule(ax, ay, radius, bx, by, radius, color);
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_oriented_rounded_rect(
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
                let lx = (px * cos + py * sin).abs();
                let ly = (-px * sin + py * cos).abs();
                let qx = (lx - bx).max(0.0);
                let qy = (ly - by).max(0.0);
                let d = (qx * qx + qy * qy).sqrt() + (lx - bx).max(ly - by).min(0.0) - r;
                if d < 1.0 {
                    self.blend_px(x, y, color, (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    fn fill_polygon(&mut self, pts: &[Vec2f], color: ColorRgba) {
        if pts.len() < 3 {
            return;
        }
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for p in pts {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        let x0 = min_x.floor().max(0.0) as i32;
        let y0 = min_y.floor().max(0.0) as i32;
        let x1 = max_x.ceil().min(self.width as f32 - 1.0) as i32;
        let y1 = max_y.ceil().min(self.height as f32 - 1.0) as i32;

        for y in y0..=y1 {
            for x in x0..=x1 {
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

    fn blit_bg_cover(&mut self, img: &image::RgbaImage) {
        let cw = self.width as f32;
        let ch = self.height as f32;
        let src_aspect = (img.width() as f32 / img.height().max(1) as f32).max(0.01);
        let dst_aspect = (cw / ch.max(1.0)).max(0.01);
        let (u0, u_span, v0, v_span) = if src_aspect > dst_aspect {
            let frac = dst_aspect / src_aspect;
            ((1.0 - frac) * 0.5, frac, 0.0, 1.0)
        } else {
            let frac = src_aspect / dst_aspect;
            (0.0, 1.0, (1.0 - frac) * 0.5, frac)
        };
        for y in 0..self.height {
            let v = v0 + (y as f32 / ch.max(1.0)) * v_span;
            for x in 0..self.width {
                let u = u0 + (x as f32 / cw.max(1.0)) * u_span;
                let px = sample_bilinear(img, u, v);
                self.blend_px(
                    x as i32,
                    y as i32,
                    ColorRgba::rgba(px[0] as u8, px[1] as u8, px[2] as u8, px[3] as u8),
                    1.0,
                );
            }
        }
    }

    fn blit_sprite_quad(&mut self, img: &image::RgbaImage, corners: &[Vec2f; 4], opacity: f32) {
        let resolved = resolve_sprite_corners(corners, img.width() as f32, img.height() as f32);
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for p in &resolved {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        let x0 = min_x.floor().max(0.0) as i32;
        let y0 = min_y.floor().max(0.0) as i32;
        let x1 = max_x.ceil().min(self.width as f32 - 1.0) as i32;
        let y1 = max_y.ceil().min(self.height as f32 - 1.0) as i32;

        let ux = resolved[1].x - resolved[0].x;
        let uy = resolved[1].y - resolved[0].y;
        let vx = resolved[3].x - resolved[0].x;
        let vy = resolved[3].y - resolved[0].y;
        let det = ux * vy - uy * vx;
        if det.abs() < 1e-4 {
            return;
        }
        let inv_det = 1.0 / det;
        let op = opacity.clamp(0.0, 1.0);

        for y in y0..=y1 {
            let dy = y as f32 + 0.5 - resolved[0].y;
            for x in x0..=x1 {
                let dx = x as f32 + 0.5 - resolved[0].x;
                let u = (dx * vy - dy * vx) * inv_det;
                let v = (ux * dy - uy * dx) * inv_det;
                if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                    let sp = sample_bilinear(img, u, v);
                    if sp[3] > 2.0 {
                        self.blend_px(
                            x,
                            y,
                            ColorRgba::rgba(sp[0] as u8, sp[1] as u8, sp[2] as u8, (sp[3] * op) as u8),
                            1.0,
                        );
                    }
                }
            }
        }
    }

    fn draw_textured_triangle(
        &mut self,
        img: &image::RgbaImage,
        v0: (Vec2f, Vec2f),
        v1: (Vec2f, Vec2f),
        v2: (Vec2f, Vec2f),
        opacity: f32,
    ) {
        let (p0, uv0) = v0;
        let (p1, uv1) = v1;
        let (p2, uv2) = v2;
        if !(p0.x.is_finite()
            && p0.y.is_finite()
            && p1.x.is_finite()
            && p1.y.is_finite()
            && p2.x.is_finite()
            && p2.y.is_finite())
        {
            return;
        }
        let area = (p1.x - p0.x) * (p2.y - p0.y) - (p2.x - p0.x) * (p1.y - p0.y);
        if area.abs() < 1e-4 || !area.is_finite() {
            return;
        }
        let min_x = p0.x.min(p1.x).min(p2.x).floor().max(0.0) as i32;
        let min_y = p0.y.min(p1.y).min(p2.y).floor().max(0.0) as i32;
        let max_x = p0.x.max(p1.x).max(p2.x).ceil().min(self.width as f32 - 1.0) as i32;
        let max_y = p0.y.max(p1.y).max(p2.y).ceil().min(self.height as f32 - 1.0) as i32;
        if min_x > max_x || min_y > max_y {
            return;
        }

        let inv_area = 1.0 / area;
        let op = opacity.clamp(0.0, 1.0);
        let eps = -1e-4_f32;

        for y in min_y..=max_y {
            let py = y as f32 + 0.5;
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let w0 = ((p1.x - px) * (p2.y - py) - (p2.x - px) * (p1.y - py)) * inv_area;
                let w1 = ((p2.x - px) * (p0.y - py) - (p0.x - px) * (p2.y - py)) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 >= eps && w1 >= eps && w2 >= eps {
                    let u = (w0 * uv0.x + w1 * uv1.x + w2 * uv2.x).clamp(0.0, 1.0);
                    let v = (w0 * uv0.y + w1 * uv1.y + w2 * uv2.y).clamp(0.0, 1.0);
                    let sp = sample_bilinear(img, u, v);
                    let a = sp[3] * op;
                    if a > 2.0 {
                        self.blend_px(
                            x,
                            y,
                            ColorRgba::rgba(sp[0] as u8, sp[1] as u8, sp[2] as u8, a as u8),
                            1.0,
                        );
                    }
                }
            }
        }
    }

    fn draw_speech_bubble(&mut self, anchor: Vec2f, text: &str, tail_dir: f32, font_size: f32) {
        let scale = (font_size / 7.5).round().max(1.0) as i32;
        let char_w = 6 * scale;
        let char_h = 7 * scale;
        let text_w = (text.chars().count() as i32 * char_w).max(char_w) as f32;
        let pad_x = 14.0;
        let pad_y = 9.0;
        let bw = text_w + pad_x * 2.0;
        let bh = char_h as f32 + pad_y * 2.0;
        let cx = anchor.x;
        let cy = anchor.y - bh * 0.5;
        let ink = ColorRgba::rgb(42, 34, 48);
        let bg = ColorRgba::rgba(255, 255, 255, 245);

        self.fill_oriented_rounded_rect(cx, cy, bw + 4.0, bh + 4.0, 13.0, 0.0, ink);
        self.fill_oriented_rounded_rect(cx, cy, bw, bh, 11.0, 0.0, bg);
        let bottom = cy + bh * 0.5;
        self.fill_polygon(
            &[
                Vec2f::new(cx - tail_dir * 8.0, bottom - 1.0),
                Vec2f::new(cx - tail_dir * 18.0, bottom + 12.0),
                Vec2f::new(cx + tail_dir * 6.0, bottom - 1.0),
            ],
            bg,
        );

        let text_col = ColorRgba::rgb(30, 34, 42);
        let mut cursor_x = (cx - text_w * 0.5) as i32;
        let top_y = (cy - char_h as f32 * 0.5) as i32;
        for ch in text.chars() {
            let glyph = glyph_5x7(ch);
            for (row, bits) in glyph.into_iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 == 1 {
                        self.fill_rect(
                            (cursor_x + col * scale) as f32,
                            (top_y + row as i32 * scale) as f32,
                            (cursor_x + (col + 1) * scale) as f32,
                            (top_y + (row as i32 + 1) * scale) as f32,
                            text_col,
                        );
                    }
                }
            }
            cursor_x += char_w;
        }
    }
}

fn point_in_poly(x: f32, y: f32, pts: &[Vec2f]) -> bool {
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let (xi, yi) = (pts[i].x, pts[i].y);
        let (xj, yj) = (pts[j].x, pts[j].y);
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi + 1e-6) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Tiny pure-Rust 5×7 ASCII bitmap font for rendering crisp speech bubble text in headless MP4s
/// with zero external font crates or system dependencies.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00000, 0b00100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
        ' ' => [0; 7],
        _ => [0b00000, 0b00000, 0b01110, 0b01010, 0b01110, 0b00000, 0b00000],
    }
}

/// Returns a bounded worker count for parallel headless frame rendering.
pub(crate) fn default_worker_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8)
}

/// Applies a linear fade multiplier (`0.0` black .. `1.0` unchanged) to an RGBA buffer in place.
pub(crate) fn apply_fade(rgba: &mut [u8], factor: f32) {
    let k = factor.clamp(0.0, 1.0);
    if k >= 0.999 {
        return;
    }
    for px in rgba.chunks_exact_mut(4) {
        px[0] = (px[0] as f32 * k) as u8;
        px[1] = (px[1] as f32 * k) as u8;
        px[2] = (px[2] as f32 * k) as u8;
    }
}

/// Renders one complete frame using the canonical `draw_list::build_scene_draw_list` command list.
#[allow(dead_code)]
pub fn render_frame_rgba(scene: &Scene, width: u32, height: u32) -> Vec<u8> {
    let mut cache = ImageCache::default();
    cache.preload_scene(scene);
    let mut canvas = Canvas::new(width, height);
    render_frame_into(&mut canvas, scene, 0.0, &cache);
    canvas.pixels
}

/// Renders one frame at `time_sec` directly into a reusable `Canvas` buffer using a thread-safe
/// preloaded `&ImageCache` (zero per-frame RGBA allocation, zero image copying!).
pub(crate) fn render_frame_into(
    canvas: &mut Canvas,
    scene: &Scene,
    time_sec: f32,
    cache: &ImageCache,
) {
    canvas.clear();
    let vp = DrawViewport::for_export(scene, canvas.width, canvas.height);
    let cmds = build_scene_draw_list_with_sizes(scene, time_sec, &vp, |p| {
        cache.get(p).map(|img| (img.width() as f32, img.height() as f32))
    });

    for cmd in &cmds {
        match cmd {
            DrawCmd::VerticalGradient { top, bottom } => canvas.fill_vertical_gradient(*top, *bottom),
            DrawCmd::BackgroundCover { path } => {
                if let Some(img) = cache.get(path) {
                    canvas.blit_bg_cover(img);
                }
            }
            DrawCmd::Rect { x0, y0, x1, y1, fill, stroke, radius } => {
                if *radius > 0.5 {
                    let cx = (x0 + x1) * 0.5;
                    let cy = (y0 + y1) * 0.5;
                    let w = (x1 - x0).max(0.0);
                    let h = (y1 - y0).max(0.0);
                    if let Some((sw, sc)) = stroke {
                        canvas.fill_oriented_rounded_rect(cx, cy, w + sw * 2.0, h + sw * 2.0, radius + sw, 0.0, *sc);
                    }
                    canvas.fill_oriented_rounded_rect(cx, cy, w, h, *radius, 0.0, *fill);
                } else {
                    if let Some((sw, sc)) = stroke {
                        canvas.fill_rect(x0 - sw, y0 - sw, x1 + sw, y1 + sw, *sc);
                    }
                    canvas.fill_rect(*x0, *y0, *x1, *y1, *fill);
                }
            }
            DrawCmd::OrientedRoundedRect { center, width, height, radius, rotation, fill, stroke } => {
                if let Some((sw, sc)) = stroke {
                    canvas.fill_oriented_rounded_rect(
                        center.x, center.y, width + sw * 2.0, height + sw * 2.0, radius + sw, *rotation, *sc,
                    );
                }
                canvas.fill_oriented_rounded_rect(center.x, center.y, *width, *height, *radius, *rotation, *fill);
            }
            DrawCmd::Circle { center, radius, fill, stroke } => {
                if let Some(f) = fill {
                    canvas.fill_circle(center.x, center.y, *radius, *f);
                }
                if let Some((sw, sc)) = stroke {
                    canvas.stroke_circle(center.x, center.y, *radius, *sw, *sc);
                }
            }
            DrawCmd::Ellipse { center, rx, ry, fill } => {
                canvas.fill_ellipse(center.x, center.y, *rx, *ry, *fill);
            }
            DrawCmd::TaperedCapsule { a, r1, b, r2, color } => {
                canvas.fill_tapered_capsule(a.x, a.y, *r1, b.x, b.y, *r2, *color);
            }
            DrawCmd::Polygon { points, fill, stroke } => {
                if let Some((sw, sc)) = stroke {
                    for i in 0..points.len() {
                        let a = points[i];
                        let b = points[(i + 1) % points.len()];
                        canvas.fill_capsule(a.x, a.y, b.x, b.y, sw * 0.5, *sc);
                    }
                }
                canvas.fill_polygon(points, *fill);
            }
            DrawCmd::Line { a, b, width, color } => {
                canvas.fill_capsule(a.x, a.y, b.x, b.y, (width * 0.5).max(0.5), *color);
            }
            DrawCmd::Polyline { points, width, color } => {
                let r = (width * 0.5).max(0.5);
                for win in points.windows(2) {
                    canvas.fill_capsule(win[0].x, win[0].y, win[1].x, win[1].y, r, *color);
                }
            }
            DrawCmd::SpriteQuad { path, corners, opacity } => {
                if let Some(img) = cache.get(path) {
                    canvas.blit_sprite_quad(img, corners, *opacity);
                }
            }
            DrawCmd::TexturedMesh { path, vertices, indices, opacity } => {
                if let Some(img) = cache.get(path) {
                    let vcount = vertices.len();
                    for &[i0, i1, i2] in indices {
                        let (a, b, c) = (i0 as usize, i1 as usize, i2 as usize);
                        if a < vcount && b < vcount && c < vcount {
                            canvas.draw_textured_triangle(img, vertices[a], vertices[b], vertices[c], *opacity);
                        }
                    }
                }
            }
            DrawCmd::SpeechBubble { anchor, text, tail_dir, font_size } => {
                canvas.draw_speech_bubble(*anchor, text, *tail_dir, *font_size);
            }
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
        "-y", "-f", "rawvideo", "-vcodec", "rawvideo", "-pix_fmt", "rgba",
        "-s", &format!("{w}x{h}"), "-r", &fps.to_string(), "-i", "-",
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
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "veryfast", "-crf", "20", "-movflags", "+faststart",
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

    // Preload all referenced PNG/JPG images once into an immutable Arc<ImageCache>
    // so every worker thread reads them with zero copies and zero locking!
    let mut raw_cache = ImageCache::default();
    raw_cache.preload_scene(scene);
    let cache = Arc::new(raw_cache);

    let workers = default_worker_count();
    let mut canvases: Vec<Canvas> = (0..workers).map(|_| Canvas::new(w, h)).collect();
    let mut batch_start = 0usize;

    while batch_start < total_frames {
        let batch_len = (total_frames - batch_start).min(workers);
        let active_canvases = &mut canvases[..batch_len];
        let cache_ref = Arc::clone(&cache);

        std::thread::scope(|s| {
            for (offset, canvas) in active_canvases.iter_mut().enumerate() {
                let frame_idx = batch_start + offset;
                let t = frame_idx as f32 / fps as f32;
                let c_ref = &cache_ref;

                s.spawn(move || {
                    let mut frame_scene = scene.clone();
                    apply_character_clips(&mut frame_scene, character_clips, t);
                    render_frame_into(canvas, &frame_scene, t, c_ref);
                });
            }
        });

        // Write rendered frames in exact sequential order into ffmpeg stdin
        for (offset, canvas) in active_canvases.iter().enumerate() {
            let frame_idx = batch_start + offset;
            stdin
                .write_all(canvas.as_bytes())
                .map_err(|e| format!("Failed writing frame {frame_idx} to ffmpeg: {e}"))?;
        }
        batch_start += batch_len;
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
    use crate::model::{demo_scene, preset_meera, MouthShape, PlaceKind};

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
    fn draw_list_parity_includes_speech_bubbles_and_foreground_canopy() {
        let mut scene = demo_scene();
        scene.apply_place(PlaceKind::JungleVillage);
        scene.characters[0].speech_text = "Namaste!".into();
        scene.characters[0].show_bubble = true;

        let vp = DrawViewport::for_export(&scene, 640, 360);
        let cmds_t0 = crate::draw_list::build_scene_draw_list(&scene, 0.0, &vp);
        let cmds_t1 = crate::draw_list::build_scene_draw_list(&scene, 1.0, &vp);

        // Identical command count across time for same scene
        assert_eq!(cmds_t0.len(), cmds_t1.len());

        // SpeechBubble command MUST be emitted so both egui preview and MP4 render it
        let has_bubble = cmds_t0.iter().any(|c| {
            matches!(c, DrawCmd::SpeechBubble { text, .. } if text == "Namaste!")
        });
        assert!(has_bubble, "Expected SpeechBubble in unified draw list");

        // Foreground canopy circles (top-left/right dark leaves) must be emitted last
        let tail_has_canopy = cmds_t0.iter().rev().take(18).any(|c| {
            matches!(c, DrawCmd::Circle { fill: Some(col), .. } if col.r == 34 && col.g == 92 && col.b == 42)
        });
        assert!(tail_has_canopy, "Expected foreground canopy at end of unified draw list");

        // Headless rasterizer with bubble vs without bubble must produce distinct pixels
        let mut scene_no_bubble = scene.clone();
        scene_no_bubble.characters[0].show_bubble = false;
        let with_b = render_frame_rgba(&scene, 320, 180);
        let without_b = render_frame_rgba(&scene_no_bubble, 320, 180);
        assert_ne!(with_b, without_b, "Speech bubble must visibly render in headless MP4 buffer");
    }

    #[test]
    fn multi_character_clips_animate_independently() {
        let mut scene = demo_scene();
        let meera = preset_meera(2, Vec2f::new(140.0, 45.0));
        scene.characters.push(meera);

        let mut clip1 = AnimationClip::new("Char1", 1.0);
        let mut c1_a = scene.characters[0].clone();
        c1_a.reset_pose();
        let mut c1_b = c1_a.clone();
        c1_b.bone_mut(7).unwrap().set_rotation_clamped(-1.2);
        clip1.upsert_keyframe(Keyframe::capture(&c1_a, 0.0, Easing::Linear));
        clip1.upsert_keyframe(Keyframe::capture(&c1_b, 1.0, Easing::Linear));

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

    #[test]
    fn textured_mesh_renders_distinct_pixels_when_bent_and_handles_oob_triangles() {
        use crate::mesh2d::{auto_bind_weights, SpriteMesh};
        use crate::model::{blank_scene, Bone, SpriteLayer, Transform2D};

        // Write a tiny RGBA PNG into temp dir so render_frame_rgba loads it identically to preview
        let tmp_png = std::env::temp_dir().join("cartoon_maker_mesh_test.png");
        let mut img = image::RgbaImage::new(64, 16);
        for y in 0..16u32 {
            for x in 0..64u32 {
                let r = ((x * 255) / 63) as u8;
                let g = ((y * 255) / 15) as u8;
                img.put_pixel(x, y, image::Rgba([r, g, 180, 255]));
            }
        }
        img.save(&tmp_png).expect("save temp mesh test PNG");
        let png_path = tmp_png.to_string_lossy().to_string();

        let mut scene = blank_scene();
        scene.show_builtin_shapes = false;
        let ch = &mut scene.characters[0];
        ch.root_position = Vec2f::ZERO;
        ch.rest_root_position = Vec2f::ZERO;
        ch.bones = vec![
            Bone {
                id: 1,
                name: "Upper".into(),
                parent: None,
                local: Transform2D { position: Vec2f::ZERO, rotation: 0.0, scale: Vec2f::ONE },
                length: 100.0,
                rest_position: Vec2f::ZERO,
                rest_rotation: 0.0,
                min_rotation: -std::f32::consts::PI,
                max_rotation: std::f32::consts::PI,
                pin_position: false,
                attachments: vec![],
            },
            Bone {
                id: 2,
                name: "Lower".into(),
                parent: Some(1),
                local: Transform2D { position: Vec2f::new(100.0, 0.0), rotation: 0.0, scale: Vec2f::ONE },
                length: 100.0,
                rest_position: Vec2f::new(100.0, 0.0),
                rest_rotation: 0.0,
                min_rotation: -std::f32::consts::PI,
                max_rotation: std::f32::consts::PI,
                pin_position: true,
                attachments: vec![],
            },
        ];

        let mut sprite = SpriteLayer {
            id: 1,
            name: "Arm".into(),
            path: png_path,
            bone_id: Some(1),
            character_id: Some(ch.id),
            offset: Vec2f::new(100.0, 0.0),
            rotation: 0.0,
            scale: 3.125, // 64*3.125 = 200px wide, 16*3.125 = 50px tall
            flip_x: false,
            opacity: 1.0,
            visible: true,
            z_order: 1,
            mesh: None,
        };
        let mut mesh = SpriteMesh::generate_grid(6, 2);
        auto_bind_weights(&mut mesh, &sprite, (64.0, 16.0), ch, &[1, 2], 35.0);
        sprite.mesh = Some(mesh);
        scene.sprites.push(sprite);

        let unbent_rgba = render_frame_rgba(&scene, 320, 180);

        scene.characters[0].bone_mut(2).unwrap().local.rotation = std::f32::consts::FRAC_PI_2;
        let bent_rgba = render_frame_rgba(&scene, 320, 180);

        assert_ne!(
            unbent_rgba, bent_rgba,
            "Bent TexturedMesh must render distinct pixels from unbent mesh"
        );

        // Verify out-of-bounds, degenerate, and non-finite triangles never panic
        let mut canvas = Canvas::new(64, 64);
        canvas.draw_textured_triangle(
            &img,
            (Vec2f::new(-500.0, -500.0), Vec2f::new(0.0, 0.0)),
            (Vec2f::new(500.0, -200.0), Vec2f::new(1.0, 0.0)),
            (Vec2f::new(10.0, 800.0), Vec2f::new(0.5, 1.0)),
            1.0,
        );
        canvas.draw_textured_triangle(
            &img,
            (Vec2f::new(10.0, 10.0), Vec2f::new(0.0, 0.0)),
            (Vec2f::new(20.0, 20.0), Vec2f::new(0.5, 0.5)),
            (Vec2f::new(30.0, 30.0), Vec2f::new(1.0, 1.0)),
            1.0,
        );
        canvas.draw_textured_triangle(
            &img,
            (Vec2f::new(f32::NAN, 0.0), Vec2f::new(0.0, 0.0)),
            (Vec2f::new(10.0, 0.0), Vec2f::new(1.0, 0.0)),
            (Vec2f::new(0.0, 10.0), Vec2f::new(0.0, 1.0)),
            1.0,
        );

        let _ = std::fs::remove_file(&tmp_png);
    }
}
