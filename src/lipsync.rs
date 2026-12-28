use std::fs;
use std::path::Path;

use crate::anim::MouthEvent;
use crate::model::MouthShape;

/// Generates automatic lip-sync viseme events from a standard PCM `.wav` file
/// (8-bit unsigned or 16-bit signed, mono or stereo) using RMS loudness analysis.
pub fn analyze_wav_lipsync(path: &Path, fps: f32) -> Result<(Vec<MouthEvent>, f32), String> {
    let data = fs::read(path).map_err(|e| format!("Could not read WAV {}: {e}", path.display()))?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("Not a valid RIFF/WAVE file.".into());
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
                return Err(format!(
                    "Only uncompressed PCM WAV (format 1) is supported, got format {audio_format}."
                ));
            }
            channels = u16::from_le_bytes([data[pos + 2], data[pos + 3]]).max(1);
            sample_rate = u32::from_le_bytes([
                data[pos + 4],
                data[pos + 5],
                data[pos + 6],
                data[pos + 7],
            ])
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

        // Zero-crossing ratio helps distinguish bright vowels/consonants (E/I/S) from O/U/A.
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
        other => Err(format!("Unsupported WAV bit depth: {other} (use 8-bit or 16-bit PCM).")),
    }
}

/// Generates instant lip-sync visemes from Hindi (Devanagari/Hinglish) or English dialogue text.
/// Great for quick storyboarding even before recording a voiceover!
pub fn generate_text_lipsync(text: &str, start_time: f32, total_duration: f32) -> Vec<MouthEvent> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }

    let usable = total_duration.max(0.4);
    let step = (usable / chars.len() as f32).clamp(0.055, 0.14);

    let mut events = Vec::new();
    let mut prev: Option<MouthShape> = None;
    let mut t = start_time.max(0.0);

    for ch in chars {
        let shape = match ch.to_ascii_lowercase() {
            'a' | 'आ' | 'अ' | 'ा' => MouthShape::Open,
            'e' | 'i' | 'इ' | 'ई' | 'ए' | 'ऐ' | 'ि' | 'ी' | 'े' | 'ै' => MouthShape::Wide,
            'o' | 'u' | 'उ' | 'ऊ' | 'ओ' | 'औ' | 'ु' | 'ू' | 'ो' | 'ौ' => MouthShape::Round,
            'm' | 'b' | 'p' | 'म' | 'ब' | 'प' | '.' | ',' | '!' | '?' | '।' => MouthShape::Closed,
            ' ' => MouthShape::Small,
            _ => MouthShape::Small,
        };

        if prev != Some(shape) {
            events.push(MouthEvent { time: t, shape });
            prev = Some(shape);
        }
        t += step;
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

    #[test]
    fn text_lipsync_maps_vowels_and_consonants() {
        let events = generate_text_lipsync("Namaste dost!", 0.0, 2.0);
        assert!(events.len() >= 4);
        assert_eq!(events.last().unwrap().shape, MouthShape::Smile);
        assert!(events.iter().any(|e| e.shape == MouthShape::Open));
    }

    #[test]
    fn wav_lipsync_decodes_pcm_buffer() {
        // Synthesize a tiny 16-bit mono WAV file in memory (silence + loud tone).
        let sr = 8000u32;
        let num_samples = 4000usize; // 0.5s
        let data_bytes = (num_samples * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..num_samples {
            let s = if i < 1600 {
                0i16
            } else {
                ((i as f32 * 0.25).sin() * 14000.0) as i16
            };
            wav.extend_from_slice(&s.to_le_bytes());
        }

        let tmp = std::env::temp_dir().join("cm_test_lipsync.wav");
        fs::write(&tmp, &wav).unwrap();
        let (events, dur) = analyze_wav_lipsync(&tmp, 20.0).unwrap();
        let _ = fs::remove_file(&tmp);

        assert!((dur - 0.5).abs() < 0.05);
        assert!(events.iter().any(|e| e.shape == MouthShape::Closed));
        assert!(events.iter().any(|e| e.shape == MouthShape::Open || e.shape == MouthShape::Round || e.shape == MouthShape::Wide));
    }
}
