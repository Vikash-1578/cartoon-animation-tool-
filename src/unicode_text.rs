use std::path::{Path, PathBuf};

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

/// Computes visual speech-bubble bounding box size `(width, height)` for wrapped Unicode/ASCII text.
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
    let bh = (lines.len().max(1) as f32 * line_h + pad_y * 2.0).max(36.0);
    (bw, bh, lines)
}

/// Escapes a path or text value for FFmpeg `drawtext` filter arguments.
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
        assert!(bw >= 76.0 && bh >= 36.0);
    }
}
