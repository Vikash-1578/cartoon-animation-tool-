use std::collections::HashMap;
use std::path::Path;

use image::RgbaImage;

use crate::assets::resolve_asset_path;
use crate::model::Scene;

/// Lightweight in-memory decoded image cache.
/// Can be preloaded once via `preload_scene` / `preload_scene_from` and shared across worker threads
/// via `Arc<ImageCache>` with zero locks and zero image copies!
#[derive(Default)]
pub struct ImageCache {
    decoded: HashMap<String, Option<RgbaImage>>,
    errors: HashMap<String, String>,
}

impl ImageCache {
    /// Preloads all unique image paths referenced by a scene (background + sprites).
    pub fn preload_scene(&mut self, scene: &Scene) {
        self.preload_scene_from(scene, None);
    }

    /// Preloads all unique image paths resolving relative paths against `project_dir`.
    pub fn preload_scene_from(&mut self, scene: &Scene, project_dir: Option<&Path>) {
        if let Some(ref bg) = scene.bg_image_path {
            let _ = self.get_or_load_from(bg, project_dir);
        }
        for sp in &scene.sprites {
            if sp.visible {
                let _ = self.get_or_load_from(&sp.path, project_dir);
            }
        }
    }

    #[allow(dead_code)]
    pub fn get_or_load(&mut self, path: &str) -> Option<&RgbaImage> {
        self.get_or_load_from(path, None)
    }

    pub fn get_or_load_from(
        &mut self,
        path: &str,
        project_dir: Option<&Path>,
    ) -> Option<&RgbaImage> {
        let key = path.trim().to_string();
        if key.is_empty() {
            return None;
        }
        if !self.decoded.contains_key(&key) {
            let resolved = resolve_asset_path(&key, project_dir);
            match load_rgba_image(&resolved) {
                Ok(img) => {
                    self.decoded.insert(key.clone(), Some(img));
                }
                Err(e) => {
                    self.errors.insert(key.clone(), e);
                    self.decoded.insert(key.clone(), None);
                }
            }
        }
        self.decoded.get(&key).and_then(|o| o.as_ref())
    }

    /// Returns any decode/IO errors captured during preloading.
    #[allow(dead_code)]
    pub fn errors(&self) -> &HashMap<String, String> {
        &self.errors
    }

    /// Thread-safe read-only lookup for preloaded images shared via `Arc<ImageCache>`.
    pub fn get(&self, path: &str) -> Option<&RgbaImage> {
        self.decoded.get(path.trim()).and_then(|o| o.as_ref())
    }

    #[allow(dead_code)]
    pub fn invalidate(&mut self, path: &str) {
        let k = path.trim();
        self.decoded.remove(k);
        self.errors.remove(k);
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.decoded.clear();
        self.errors.clear();
    }
}

/// Decodes a PNG or JPEG file from disk into straight RGBA8 pixels.
pub fn load_rgba_image(path: &Path) -> Result<RgbaImage, String> {
    let img =
        image::open(path).map_err(|e| format!("Could not open image {}: {e}", path.display()))?;
    Ok(img.to_rgba8())
}

/// Samples an RGBA image using bilinear filtering (normalized UV in 0..1).
pub fn sample_bilinear(img: &RgbaImage, u: f32, v: f32) -> [f32; 4] {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return [0.0; 4];
    }
    let fx = (u * (w as f32 - 1.0)).clamp(0.0, (w as f32 - 1.0).max(0.0));
    let fy = (v * (h as f32 - 1.0)).clamp(0.0, (h as f32 - 1.0).max(0.0));
    let x0 = fx.floor() as u32;
    let y0 = fy.floor() as u32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let p00 = img.get_pixel(x0, y0).0;
    let p10 = img.get_pixel(x1, y0).0;
    let p01 = img.get_pixel(x0, y1).0;
    let p11 = img.get_pixel(x1, y1).0;

    let mut out = [0.0_f32; 4];
    for c in 0..4 {
        let top = p00[c] as f32 + (p10[c] as f32 - p00[c] as f32) * tx;
        let bot = p01[c] as f32 + (p11[c] as f32 - p01[c] as f32) * tx;
        out[c] = top + (bot - top) * ty;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinear_sampling_handles_edges_and_midpoint() {
        let mut img = RgbaImage::new(2, 2);
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 255]));
        img.put_pixel(1, 0, image::Rgba([255, 0, 0, 255]));
        img.put_pixel(0, 1, image::Rgba([0, 255, 0, 255]));
        img.put_pixel(1, 1, image::Rgba([255, 255, 0, 255]));

        let mid = sample_bilinear(&img, 0.5, 0.5);
        assert!((mid[0] - 127.5).abs() < 1.0);
        assert!((mid[1] - 127.5).abs() < 1.0);
        assert!((mid[3] - 255.0).abs() < 1.0);
    }
}
