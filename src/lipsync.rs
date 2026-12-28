use std::fs;
use std::path::Path;

use crate::anim::MouthEvent;
use crate::model::MouthShape;

/// Probes basic PCM WAV header metadata `(duration_sec, sample_rate, channels, bits_per_sample)`.
/// Validates RIFF/WAVE signature, uncompressed PCM format, bit depth, and non-empty data chunk.
pub fn probe_wav_metadata(path: &Path) -> Result<(f32, u32, u16, u16), String> {
    let data = fs::read(path).map_err(|e| format!("Could not read WAV {}: {e}", path.display()))?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(
            "Not a valid RIFF/WAVE file. Only uncompressed PCM .wav files are supported.".into(),
        );
    }

    let mut pos = 12usize;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut data_len = 0usize;
    let mut found_fmt = false;
    let mut found_data = false;

    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        pos += 8;
        if pos + size > data.len() {
            return Err("WAV file is truncated (chunk extends past end of file).".into());
        }
        if id == b"fmt " && size >= 16 {
            let audio_format = u16::from_le_bytes([data[pos], data[pos + 1]]);
            if audio_format != 1 {
                let kind = match audio_format {
                    3 => "IEEE float",
                    6 | 7 => "A-law/mu-law compressed",
                    _ => "compressed/non-PCM",
                };
                return Err(format!(
                    "Unsupported WAV encoding: {kind} (format {audio_format}). Convert to 16-bit or 24-bit PCM WAV via ffmpeg."
                ));
            }
            channels = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
            sample_rate =
                u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]);
            bits_per_sample = u16::from_le_bytes([data[pos + 14], data[pos + 15]]);
            found_fmt = true;
        } else if id == b"data" {
            data_len = size;
            found_data = true;
        }
        pos += size + (size % 2);
    }

    if !found_fmt {
        return Err("WAV file is missing fmt chunk.".into());
    }
    if !found_data || data_len == 0 {
        return Err("WAV file has no audio data.".into());
    }
    if channels == 0 || sample_rate == 0 {
        return Err("WAV file reports zero channels or zero sample rate.".into());
    }
    if !matches!(bits_per_sample, 8 | 16 | 24) {
        return Err(format!(
            "Unsupported WAV bit depth: {bits_per_sample}-bit (supported: 8/16/24-bit PCM)."
        ));
    }
    let bytes_per_sample = (bits_per_sample / 8) as usize;
    let frame_bytes = bytes_per_sample * channels as usize;
    let frames = data_len / frame_bytes.max(1);
    let duration = frames as f32 / sample_rate as f32;
    Ok((duration, sample_rate, channels, bits_per_sample))
}

/// Generates automatic lip-sync viseme events from a standard PCM `.wav` file
/// (8-bit unsigned, 16-bit signed, or 24-bit signed, mono or stereo) using RMS loudness + zero-crossing analysis.
pub fn analyze_wav_lipsync(path: &Path, fps: f32) -> Result<(Vec<MouthEvent>, f32), String> {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if lower != "wav" && lower != "wave" {
            return Err(format!(
                "Unsupported audio format '.{lower}'. Please provide a PCM .wav file (convert via: ffmpeg -i input.{lower} -acodec pcm_s16le output.wav)."
            ));
        }
    }

    let data = fs::read(path).map_err(|e| format!("Could not read WAV {}: {e}", path.display()))?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(
            "Not a valid RIFF/WAVE file. Only uncompressed PCM .wav files are supported.".into(),
        );
    }

    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut sample_rate = 16000u32;
    let mut bits_per_sample = 16u16;
    let mut pcm_bytes: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        pos += 8;
        if pos + size > data.len() {
            break;
        }
        if id == b"fmt " && size >= 16 {
            let audio_format = u16::from_le_bytes([data[pos], data[pos + 1]]);
            if audio_format != 1 {
                let kind = match audio_format {
                    3 => "IEEE float",
                    6 | 7 => "A-law/mu-law compressed",
                    _ => "compressed/non-PCM",
                };
                return Err(format!(
                    "Unsupported WAV encoding: {kind} (format {audio_format}). Convert to 16-bit or 24-bit PCM WAV via ffmpeg."
                ));
            }
            channels = u16::from_le_bytes([data[pos + 2], data[pos + 3]]).max(1);
            sample_rate =
                u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                    .max(1);
            bits_per_sample = u16::from_le_bytes([data[pos + 14], data[pos + 15]]);
        } else if id == b"data" {
            pcm_bytes = Some(&data[pos..pos + size]);
            break;
        }
        pos += size + (size % 2);
    }

    let pcm = pcm_bytes.ok_or_else(|| "WAV file has no audio data chunk.".to_string())?;
    let samples = decode_mono_samples(pcm, channels, bits_per_sample)?;
    if samples.is_empty() {
        return Err("WAV file contains zero samples.".into());
    }

    let duration = samples.len() as f32 / sample_rate as f32;
    let step_sec = (1.0 / fps.clamp(8.0, 30.0)).max(0.05);
    let win = ((sample_rate as f32 * step_sec) as usize).max(1);

    let mut events = Vec::new();
    let mut prev_shape: Option<MouthShape> = None;
    let mut frame = 0usize;

    while frame * win < samples.len() {
        let start = frame * win;
        let end = (start + win).min(samples.len());
        let slice = &samples[start..end];

        let sum_sq: f32 = slice.iter().map(|s| s * s).sum();
        let rms = (sum_sq / slice.len() as f32).sqrt();

        let mut zc = 0usize;
        for pair in slice.windows(2) {
            if (pair[0] >= 0.0) != (pair[1] >= 0.0) {
                zc += 1;
            }
        }
        let zcr = zc as f32 / slice.len() as f32;

        let shape = if rms < 0.03 {
            MouthShape::Closed
        } else if rms < 0.08 {
            MouthShape::Small
        } else if zcr > 0.14 {
            MouthShape::Wide
        } else if rms > 0.22 {
            MouthShape::Open
        } else {
            MouthShape::Round
        };

        if prev_shape != Some(shape) {
            events.push(MouthEvent {
                time: frame as f32 * step_sec,
                shape,
            });
            prev_shape = Some(shape);
        }

        frame += 1;
    }

    events.push(MouthEvent {
        time: duration,
        shape: MouthShape::Smile,
    });

    Ok((events, duration))
}

fn decode_mono_samples(pcm: &[u8], channels: u16, bits: u16) -> Result<Vec<f32>, String> {
    let ch = channels as usize;
    match bits {
        8 => {
            let mut out = Vec::with_capacity(pcm.len() / ch);
            for frame in pcm.chunks_exact(ch) {
                let sum: f32 = frame.iter().map(|&b| (b as f32 - 128.0) / 128.0).sum();
                out.push(sum / ch as f32);
            }
            Ok(out)
        }
        16 => {
            let stride = 2 * ch;
            let mut out = Vec::with_capacity(pcm.len() / stride);
            for frame in pcm.chunks_exact(stride) {
                let mut sum = 0.0_f32;
                for c in 0..ch {
                    let s = i16::from_le_bytes([frame[c * 2], frame[c * 2 + 1]]) as f32 / 32768.0;
                    sum += s;
                }
                out.push(sum / ch as f32);
            }
            Ok(out)
        }
        24 => {
            let stride = 3 * ch;
            let mut out = Vec::with_capacity(pcm.len() / stride);
            for frame in pcm.chunks_exact(stride) {
                let mut sum = 0.0_f32;
                for c in 0..ch {
                    let b0 = frame[c * 3];
                    let b1 = frame[c * 3 + 1];
                    let b2 = frame[c * 3 + 2];
                    // Sign-extend 24-bit little-endian integer into i32
                    let raw =
                        i32::from_le_bytes([b0, b1, b2, if b2 & 0x80 != 0 { 0xFF } else { 0x00 }]);
                    sum += raw as f32 / 8_388_608.0;
                }
                out.push(sum / ch as f32);
            }
            Ok(out)
        }
        other => Err(format!(
            "Unsupported WAV bit depth: {other}-bit. Please use 8-bit, 16-bit, or 24-bit PCM WAV."
        )),
    }
}

/// Generates lip-sync visemes from Hindi (Devanagari/Hinglish) or English dialogue text.
/// Groups common Hinglish digraphs (`aa`, `ee`, `ii`, `oo`, `uu`, `ch`, `sh`, `th`, `dh`, `bh`, `ph`, `kh`, `gh`)
/// for smoother, more natural mouth animation.
pub fn generate_text_lipsync(text: &str, start_time: f32, total_duration: f32) -> Vec<MouthEvent> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }

    // Tokenize into viseme units (grouping Hinglish digraphs first!)
    let mut tokens: Vec<(MouthShape, f32)> = Vec::new(); // (viseme, relative weight)
    let mut i = 0usize;
    while i < chars.len() {
        let c0 = chars[i].to_ascii_lowercase();
        if i + 1 < chars.len() {
            let c1 = chars[i + 1].to_ascii_lowercase();
            let digraph = match (c0, c1) {
                ('a', 'a') => Some((MouthShape::Open, 1.6)),
                ('e', 'e') | ('i', 'i') => Some((MouthShape::Wide, 1.5)),
                ('o', 'o') | ('u', 'u') => Some((MouthShape::Round, 1.5)),
                ('p', 'h') | ('b', 'h') => Some((MouthShape::Closed, 1.1)),
                ('c', 'h') | ('s', 'h') | ('t', 'h') | ('d', 'h') | ('k', 'h') | ('g', 'h') => {
                    Some((MouthShape::Small, 1.15))
                }
                _ => None,
            };
            if let Some(tok) = digraph {
                tokens.push(tok);
                i += 2;
                continue;
            }
        }

        let (shape, weight) = match c0 {
            'a' | 'आ' | 'अ' | 'ा' => (MouthShape::Open, 1.1),
            'e' | 'i' | 'इ' | 'ई' | 'ए' | 'ऐ' | 'ि' | 'ी' | 'े' | 'ै' => {
                (MouthShape::Wide, 1.0)
            }
            'o' | 'u' | 'उ' | 'ऊ' | 'ओ' | 'औ' | 'ु' | 'ू' | 'ो' | 'ौ' => {
                (MouthShape::Round, 1.05)
            }
            'm' | 'b' | 'p' | 'म' | 'ब' | 'प' => (MouthShape::Closed, 0.85),
            '.' | ',' | '!' | '?' | '।' => (MouthShape::Closed, 1.25),
            ' ' => (MouthShape::Small, 0.65),
            _ => (MouthShape::Small, 0.85),
        };
        tokens.push((shape, weight));
        i += 1;
    }

    let total_weight: f32 = tokens.iter().map(|(_, w)| *w).sum::<f32>().max(0.01);
    let usable = total_duration.max(0.4);
    let unit = usable / total_weight;

    let mut events = Vec::new();
    let mut prev: Option<MouthShape> = None;
    let mut t = start_time.max(0.0);

    for (shape, weight) in tokens {
        if prev != Some(shape) {
            events.push(MouthEvent { time: t, shape });
            prev = Some(shape);
        }
        t += weight * unit;
    }

    events.push(MouthEvent {
        time: t,
        shape: MouthShape::Smile,
    });
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_wav_bytes(
        sample_rate: u32,
        bits: u16,
        audio_format: u16,
        samples_i32: &[i32],
    ) -> Vec<u8> {
        let bytes_per_sample = (bits / 8) as usize;
        let data_bytes = (samples_i32.len() * bytes_per_sample) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&audio_format.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * bytes_per_sample as u32).to_le_bytes());
        wav.extend_from_slice(&(bytes_per_sample as u16).to_le_bytes());
        wav.extend_from_slice(&bits.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());

        for &s in samples_i32 {
            match bits {
                8 => wav.push(((s >> 16) + 128).clamp(0, 255) as u8),
                16 => wav.extend_from_slice(&((s >> 8) as i16).to_le_bytes()),
                24 => {
                    let b = s.to_le_bytes();
                    wav.extend_from_slice(&[b[0], b[1], b[2]]);
                }
                _ => {}
            }
        }
        wav
    }

    #[test]
    fn text_lipsync_groups_hinglish_digraphs() {
        let events = generate_text_lipsync("Aaj ka khana bhooth", 0.0, 2.0);
        assert!(events.len() >= 4);
        assert_eq!(events.first().unwrap().shape, MouthShape::Open); // "aa"
        assert!(events.iter().any(|e| e.shape == MouthShape::Round)); // "oo"
        assert!(events.iter().any(|e| e.shape == MouthShape::Closed)); // "bh"
        assert_eq!(events.last().unwrap().shape, MouthShape::Smile);
    }

    #[test]
    fn wav_lipsync_decodes_16bit_and_24bit_pcm() {
        let sr = 8000u32;
        let samples: Vec<i32> = (0..4000)
            .map(|i| {
                if i < 1600 {
                    0
                } else {
                    ((i as f32 * 0.25).sin() * 4_000_000.0) as i32
                }
            })
            .collect();

        // 16-bit
        let tmp16 = std::env::temp_dir().join("cm_test_lipsync_16.wav");
        fs::write(&tmp16, build_wav_bytes(sr, 16, 1, &samples)).unwrap();
        let (ev16, dur16) = analyze_wav_lipsync(&tmp16, 20.0).unwrap();
        let _ = fs::remove_file(&tmp16);
        assert!((dur16 - 0.5).abs() < 0.05);
        assert!(ev16.iter().any(|e| e.shape == MouthShape::Closed));

        // 24-bit
        let tmp24 = std::env::temp_dir().join("cm_test_lipsync_24.wav");
        fs::write(&tmp24, build_wav_bytes(sr, 24, 1, &samples)).unwrap();
        let (ev24, dur24) = analyze_wav_lipsync(&tmp24, 20.0).unwrap();
        let _ = fs::remove_file(&tmp24);
        assert!((dur24 - 0.5).abs() < 0.05);
        assert!(ev24.iter().any(|e| e.shape == MouthShape::Closed));
        assert!(ev24.iter().any(|e| matches!(
            e.shape,
            MouthShape::Open | MouthShape::Round | MouthShape::Wide
        )));
    }

    #[test]
    fn wav_lipsync_rejects_unsupported_formats_clearly() {
        let mp3_err = analyze_wav_lipsync(Path::new("voice.mp3"), 30.0).unwrap_err();
        assert!(mp3_err.contains("Unsupported audio format '.mp3'"));
        assert!(mp3_err.contains("ffmpeg"));

        let tmp_float = std::env::temp_dir().join("cm_test_float.wav");
        fs::write(&tmp_float, build_wav_bytes(8000, 32, 3, &[0, 0, 0, 0])).unwrap();
        let float_err = analyze_wav_lipsync(&tmp_float, 20.0).unwrap_err();
        let _ = fs::remove_file(&tmp_float);
        assert!(float_err.contains("IEEE float"));
    }
}
