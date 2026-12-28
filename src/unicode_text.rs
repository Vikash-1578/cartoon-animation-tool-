use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::assets::{resolve_asset_path, validate_font_asset};

/// Discovers a locally installed Unicode / Devanagari-capable TrueType/OpenType/TTC font
/// cross-platform without hardcoding any user-specific path.
pub fn discover_unicode_font() -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates: &[&str] = &[
        "C:/Windows/Fonts/mangal.ttf",
        "C:/Windows/Fonts/Nirmala.ttc",
        "C:/Windows/Fonts/kokila.ttf",
        "C:/Windows/Fonts/aparaj.ttf",
        "C:/Windows/Fonts/NotoSansDevanagari-Regular.ttf",
        "C:/Windows/Fonts/segoeui.ttf",
    ];
    #[cfg(target_os = "macos")]
    let candidates: &[&str] = &[
        "/System/Library/Fonts/Supplemental/DevanagariSangamMN.ttc",
        "/System/Library/Fonts/Kohinoor.ttc",
        "/Library/Fonts/NotoSansDevanagari-Regular.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
    ];
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let candidates: &[&str] = &[
        "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansDevanagari-Regular.ttf",
        "/usr/share/fonts/truetype/lohit-devanagari/Lohit-Devanagari.ttf",
        "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];

    for c in candidates {
        let p = Path::new(c);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

/// Strictly resolves & validates a font path.
/// - If `explicit` is `Some`, it MUST exist, be readable, and have a valid TTF/OTF/TTC header
///   (never silently substituted with another font!).
/// - Otherwise falls back to `discover_unicode_font()`.
/// - When `requires_unicode` is true and no font is found, returns an actionable error.
pub fn resolve_and_validate_font(
    explicit: Option<&Path>,
    configured: Option<&str>,
    project_dir: Option<&Path>,
    requires_unicode: bool,
) -> Result<Option<PathBuf>, String> {
    let raw_explicit = explicit
        .map(|p| p.to_string_lossy().to_string())
        .or_else(|| {
            configured
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });

    if let Some(raw) = raw_explicit {
        let entry = validate_font_asset(&raw, "Configured Unicode font", true, project_dir);
        if !entry.status.is_ok() {
            return Err(format!(
                "Invalid font '{}' [{}]: {} Fix: {}",
                raw,
                entry.status.label(),
                entry.message,
                entry.recovery_hint
            ));
        }
        return Ok(Some(resolve_asset_path(&raw, project_dir)));
    }

    match discover_unicode_font() {
        Some(p) => Ok(Some(p)),
        None if requires_unicode => Err(
            "Hindi/Unicode text requires a Devanagari-capable .ttf/.otf/.ttc font, but none was found on this system. Pass --unicode-font <path-to-font>."
                .into(),
        ),
        None => Ok(None),
    }
}

/// Registers a locally discovered Devanagari/Unicode fallback font inside `egui`
/// so Hindi, Hinglish, and English speech bubbles render cleanly in the live editor.
pub fn install_egui_unicode_fallback(ctx: &eframe::egui::Context) -> Option<PathBuf> {
    let font_path = discover_unicode_font()?;
    let bytes = std::fs::read(&font_path).ok()?;
    let mut fonts = eframe::egui::FontDefinitions::default();
    fonts.font_data.insert(
        "unicode_fallback".to_owned(),
        eframe::egui::FontData::from_owned(bytes),
    );
    fonts
        .families
        .entry(eframe::egui::FontFamily::Proportional)
        .or_default()
        .push("unicode_fallback".to_owned());
    fonts
        .families
        .entry(eframe::egui::FontFamily::Monospace)
        .or_default()
        .push("unicode_fallback".to_owned());
    ctx.set_fonts(fonts);
    Some(font_path)
}

/// Returns `true` if `text` contains any non-ASCII characters (e.g. Hindi/Devanagari).
pub fn contains_unicode_text(text: &str) -> bool {
    !text.is_ascii()
}

/// Wraps text into lines of at most `max_chars` Unicode scalar values, splitting on whitespace when possible.
pub fn wrap_unicode_text(text: &str, max_chars: usize) -> Vec<String> {
    let limit = max_chars.max(6);
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        let mut current = String::new();
        let mut cur_len = 0usize;
        for word in raw_line.split_whitespace() {
            let wlen = word.chars().count();
            if cur_len == 0 {
                current.push_str(word);
                cur_len = wlen;
            } else if cur_len + 1 + wlen <= limit {
                current.push(' ');
                current.push_str(word);
                cur_len += 1 + wlen;
            } else {
                lines.push(current);
                current = word.to_string();
                cur_len = wlen;
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() && !text.trim().is_empty() {
        lines.push(text.trim().to_string());
    }
    lines
}

/// Computes visual speech-bubble bounding box size `(width, height, wrapped_lines)` for Unicode/ASCII text.
pub fn estimate_bubble_size(text: &str, font_size: f32) -> (f32, f32, Vec<String>) {
    let lines = wrap_unicode_text(text, 28);
    let max_cols = lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(4)
        .max(4) as f32;
    let char_w = font_size * 0.62;
    let line_h = font_size * 1.55;
    let pad_x = 18.0;
    let pad_y = 14.0;
    let bw = (max_cols * char_w + pad_x * 2.0).max(76.0);
    let bh = (lines.len().max(1) as f32 * line_h + pad_y * 2.0).max(38.0);
    (bw, bh, lines)
}

/// Escapes a path value for FFmpeg `drawtext` filter arguments.
pub fn escape_ffmpeg_path(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(normalized.len() + 8);
    for ch in normalized.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("\\'"),
            '%' => out.push_str("\\%"),
            c => out.push(c),
        }
    }
    out
}

/// Tightly cropped, transparent RGBA bitmap of HarfBuzz-shaped Unicode/Devanagari/English text.
/// Cached once per unique `(text, font_size)` and blitted per frame inside the moving speech bubble
/// so text NEVER drifts from its bubble during camera pans, zooms, walks, flips, or transitions!
#[derive(Debug, Clone)]
pub struct TextSprite {
    pub width: u32,
    pub height: u32,
    /// Straight RGBA8 pixels (`width * height * 4`).
    pub pixels: Vec<u8>,
}

/// Thread-safe immutable cache of pre-rasterized shaped speech-bubble text sprites.
#[derive(Default, Clone)]
pub struct TextSpriteCache {
    entries: HashMap<(String, u32), TextSprite>,
}

impl TextSpriteCache {
    /// Returns the exact cached sprite for `(text, font_size)` or the nearest cached size
    /// for `text` so animated camera zoom NEVER misses a cache entry and leaves a blank bubble!
    pub fn get(&self, text: &str, font_size: f32) -> Option<&TextSprite> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let target = font_size.round().clamp(12.0, 48.0) as u32;
        if let Some(exact) = self.entries.get(&(trimmed.to_string(), target)) {
            return Some(exact);
        }
        self.entries
            .iter()
            .filter(|((t, _), _)| t == trimmed)
            .min_by_key(|((_, fs), _)| fs.abs_diff(target))
            .map(|(_, sp)| sp)
    }

    pub fn ensure_rasterized(
        &mut self,
        text: &str,
        font_size: f32,
        font_path: &Path,
    ) -> Result<(), String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let fs_key = font_size.round().clamp(12.0, 48.0) as u32;
        let key = (trimmed.to_string(), fs_key);
        if self.entries.contains_key(&key) {
            return Ok(());
        }
        let sprite = rasterize_text_sprite(trimmed, fs_key as f32, font_path)?;
        self.entries.insert(key, sprite);
        Ok(())
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Rasterizes wrapped Unicode/Devanagari/English text into a tightly cropped transparent RGBA sprite
/// using FFmpeg's HarfBuzz + FreeType `drawtext` filter ONCE (zero per-frame FFmpeg filters!).
pub fn rasterize_text_sprite(
    text: &str,
    font_size: f32,
    font_path: &Path,
) -> Result<TextSprite, String> {
    let lines = wrap_unicode_text(text, 28);
    let wrapped = lines.join("\n");
    let max_cols = lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(4)
        .max(4) as f32;
    let canvas_w = ((max_cols * font_size * 1.15) + 48.0)
        .clamp(128.0, 1400.0)
        .ceil() as u32;
    let canvas_h = ((lines.len().max(1) as f32 * font_size * 2.1) + 40.0)
        .clamp(64.0, 600.0)
        .ceil() as u32;
    // Keep even dimensions for FFmpeg rawvideo consistency
    let cw = canvas_w & !1;
    let ch = canvas_h & !1;

    let dummy = std::env::temp_dir().join("cm_txtsprite.txt");
    let txt_path = crate::export_verify::temp_sibling_path(&dummy, "txt");
    std::fs::write(&txt_path, wrapped.as_bytes())
        .map_err(|e| format!("Failed writing temp text file: {e}"))?;

    let font_esc = escape_ffmpeg_path(font_path);
    let txt_esc = escape_ffmpeg_path(&txt_path);
    let fs_int = font_size.round().clamp(12.0, 48.0) as u32;
    let filter = format!(
        "format=rgba,drawtext=fontfile='{font_esc}':textfile='{txt_esc}':fontcolor=0x1e222a:fontsize={fs_int}:line_spacing=6:text_align=C:x=(w-text_w)/2:y=(h-text_h)/2"
    );

    let out = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("color=c=black@0.0:s={cw}x{ch}:d=0.1,format=rgba"),
            "-vf",
            &filter,
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();

    let _ = std::fs::remove_file(&txt_path);

    let out = out.map_err(|e| format!("Failed running ffmpeg to rasterize text: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "Failed shaping text with font '{}': {}",
            font_path.display(),
            err.trim()
        ));
    }

    let expected_len = (cw as usize) * (ch as usize) * 4;
    if out.stdout.len() < expected_len {
        return Err(format!(
            "Text rasterization produced truncated buffer ({} < {expected_len} bytes).",
            out.stdout.len()
        ));
    }
    let raw = &out.stdout[..expected_len];

    // Tightly crop to non-zero alpha pixels (+2px padding) so bubble bounds match actual shaped glyphs!
    let mut min_x = cw;
    let mut min_y = ch;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut any_opaque = false;

    for y in 0..ch {
        let row_off = (y as usize) * (cw as usize) * 4;
        for x in 0..cw {
            let a = raw[row_off + (x as usize) * 4 + 3];
            if a > 8 {
                any_opaque = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }

    if !any_opaque {
        return Err(format!(
            "Font '{}' rendered zero visible glyphs for text '{}'. Check Devanagari/Unicode glyph coverage.",
            font_path.display(),
            trimmed_preview(text)
        ));
    }

    let pad = 2u32;
    let cx0 = min_x.saturating_sub(pad);
    let cy0 = min_y.saturating_sub(pad);
    let cx1 = (max_x + pad + 1).min(cw);
    let cy1 = (max_y + pad + 1).min(ch);
    let tw = cx1 - cx0;
    let th = cy1 - cy0;

    let mut cropped = vec![0u8; (tw as usize) * (th as usize) * 4];
    for y in 0..th {
        let src_start = (((cy0 + y) as usize) * (cw as usize) + (cx0 as usize)) * 4;
        let dst_start = (y as usize) * (tw as usize) * 4;
        let row_bytes = (tw as usize) * 4;
        cropped[dst_start..dst_start + row_bytes]
            .copy_from_slice(&raw[src_start..src_start + row_bytes]);
    }

    Ok(TextSprite {
        width: tw,
        height: th,
        pixels: cropped,
    })
}

fn trimmed_preview(s: &str) -> String {
    s.chars().take(24).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_detection_and_wrapping_preserve_hindi_text() {
        assert!(contains_unicode_text("नमस्ते दोस्तों!"));
        assert!(!contains_unicode_text("Hello world!"));
        let lines = wrap_unicode_text("आइए आइए! जंगल ढाबा का गरम और स्वादिष्ट खाना तैयार है!", 22);
        assert!(lines.len() >= 2);
        let rejoined = lines.join(" ");
        assert!(rejoined.contains("जंगल ढाबा"));
        assert!(rejoined.contains("स्वादिष्ट"));

        let (bw, bh, _) = estimate_bubble_size("नमस्ते!", 16.0);
        assert!(bw >= 76.0 && bh >= 38.0);
    }

    #[test]
    fn missing_or_corrupt_explicit_font_returns_actionable_error_without_silent_fallback() {
        let err_missing = resolve_and_validate_font(
            Some(Path::new("Z:/definitely_missing_font_999.ttf")),
            None,
            None,
            true,
        )
        .unwrap_err();
        assert!(err_missing.contains("Missing"));
        assert!(err_missing.contains("Fix:"));

        let bad_font = std::env::temp_dir().join("cm_bad_unicode_font.ttf");
        std::fs::write(&bad_font, b"NOT_A_FONT").unwrap();
        let err_corrupt = resolve_and_validate_font(Some(&bad_font), None, None, true).unwrap_err();
        let _ = std::fs::remove_file(&bad_font);
        assert!(err_corrupt.contains("Corrupt"));
    }

    #[test]
    fn text_sprite_rasterizer_shapes_hindi_and_caches_unique_entries() {
        let Some(font) = discover_unicode_font() else {
            return;
        };
        let mut cache = TextSpriteCache::default();
        for phrase in [
            "नमस्ते! मैं चिंटू हूँ।",
            "क्या तुम मेरे साथ चलोगे?",
            "आज हम एक नई कहानी सुनेंगे।",
            "मुझे विश्वास नहीं हो रहा है!",
            "Chintu, तुम यहाँ कैसे आए?",
        ] {
            cache
                .ensure_rasterized(phrase, 18.0, &font)
                .expect("rasterize Hindi text");
            let sp = cache.get(phrase, 18.0).expect("cached sprite");
            assert!(sp.width >= 20 && sp.height >= 12);
        }
        assert_eq!(cache.len(), 5);
    }
}
