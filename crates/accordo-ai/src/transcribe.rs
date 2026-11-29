//! Transcripción polifónica de audio a notas con Basic Pitch (Spotify,
//! Apache-2.0). El modelo es pequeño (≈230 KB) y va incluido en el binario.
//!
//! Qué hace bien: instrumentos melódicos y armónicos con ataques claros
//! (voz, viento, cuerda, piano, guitarra). Límites: no separa instrumentos,
//! no detecta percusión, confunde armónicos en mezclas densas y no estima
//! la dinámica fina. Cada nota lleva su confianza.

use accordo_audio::{AudioBuffer, resample::resample};
use serde::Serialize;
use tract_onnx::prelude::*;

use crate::AiError;

const MODEL: &[u8] = include_bytes!("../models/basic-pitch/nmp.onnx");

pub const SAMPLE_RATE: u32 = 22_050;
const FFT_HOP: usize = 256;
/// Muestras por ventana: 2 s − un salto.
const WINDOW: usize = SAMPLE_RATE as usize * 2 - FFT_HOP;
const FRAMES_PER_WINDOW: usize = 172;
const OVERLAP_FRAMES: usize = 30;
const OVERLAP: usize = OVERLAP_FRAMES * FFT_HOP;
const HOP: usize = WINDOW - OVERLAP;
const N_PITCHES: usize = 88;
const MIDI_OFFSET: u8 = 21;
const ENERGY_TOL: usize = 11;
const MAGIC_ALIGNMENT_OFFSET: f64 = 0.0018;

/// Duración máxima aceptada (para no bloquear la sesión indefinidamente).
pub const MAX_SECONDS: f64 = 20.0 * 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Umbral de ataque (0..1). Más alto = menos notas.
    pub onset_threshold: f32,
    /// Umbral para que una nota siga sonando (0..1).
    pub frame_threshold: f32,
    /// Duración mínima de nota en milisegundos.
    pub min_note_ms: f64,
    /// Rango MIDI admitido (inclusive).
    pub min_midi: u8,
    pub max_midi: u8,
    /// Descarta notas con activación media menor (0 = como Basic Pitch).
    /// Los armónicos fuertes aparecen como notas débiles (≈0,35).
    pub min_amplitude: f32,
}

impl Default for Options {
    /// Valores por defecto de Basic Pitch.
    fn default() -> Self {
        Self {
            onset_threshold: 0.5,
            frame_threshold: 0.3,
            min_note_ms: 127.7,
            min_midi: 21,
            max_midi: 108,
            min_amplitude: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedNote {
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub midi: u8,
    /// Activación media del modelo (0..1): se usa como confianza e intensidad.
    pub amplitude: f32,
}

pub struct Transcriber {
    model: std::sync::Arc<TypedRunnableModel>,
    /// Índices de las salidas «note» y «onset».
    note_out: usize,
    onset_out: usize,
}

impl Transcriber {
    pub fn new() -> Result<Self, AiError> {
        let typed = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(MODEL))?
            .with_input_fact(0, f32::fact([1, WINDOW, 1]).into())?
            .into_optimized()?;
        // Basic Pitch: «:1» = notas, «:2» = ataques, «:0» = contorno.
        let find = |name: &str| -> Result<usize, AiError> {
            typed
                .output_outlets()?
                .iter()
                .position(|o| typed.outlet_label(*o) == Some(name))
                .ok_or_else(|| AiError::Model(format!("output {name} not found")))
        };
        let note_out = find("StatefulPartitionedCall:1")?;
        let onset_out = find("StatefulPartitionedCall:2")?;
        Ok(Self {
            model: typed.into_runnable()?,
            note_out,
            onset_out,
        })
    }

    /// Activaciones crudas (notas, ataques), `frames × 88`, de audio mono a 22 050 Hz.
    /// `progress` recibe 0..1 y devuelve `false` para cancelar.
    pub fn activations(
        &self,
        mono: &[f32],
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<(Matrix, Matrix), AiError> {
        let mut padded = vec![0.0f32; OVERLAP / 2];
        padded.extend_from_slice(mono);
        let starts: Vec<usize> = (0..padded.len()).step_by(HOP).collect();
        let half = OVERLAP_FRAMES / 2;
        let (mut notes, mut onsets) = (Vec::new(), Vec::new());
        for (n, &i) in starts.iter().enumerate() {
            if !progress(n as f32 / starts.len() as f32) {
                return Err(AiError::Cancelled);
            }
            let mut w = padded[i..(i + WINDOW).min(padded.len())].to_vec();
            w.resize(WINDOW, 0.0);
            let input = tract_ndarray::Array3::from_shape_vec((1, WINDOW, 1), w)
                .map_err(|e| AiError::Model(e.to_string()))?
                .into_tensor();
            let out = self.model.run(tvec!(input.into()))?;
            let note = out[self.note_out].to_plain_array_view::<f32>()?;
            let onset = out[self.onset_out].to_plain_array_view::<f32>()?;
            for f in half..FRAMES_PER_WINDOW - half {
                let mut a = [0.0; N_PITCHES];
                let mut b = [0.0; N_PITCHES];
                for p in 0..N_PITCHES {
                    a[p] = note[[0, f, p]];
                    b[p] = onset[[0, f, p]];
                }
                notes.push(a);
                onsets.push(b);
            }
        }
        progress(1.0);
        let per_window = FRAMES_PER_WINDOW - OVERLAP_FRAMES;
        let keep = (mono.len() as f64 / HOP as f64 * per_window as f64) as usize;
        notes.truncate(keep);
        onsets.truncate(keep);
        Ok((notes, onsets))
    }

    /// Transcribe un búfer de audio (cualquier frecuencia, estéreo o mono).
    pub fn transcribe(
        &self,
        audio: &AudioBuffer,
        options: &Options,
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Vec<DetectedNote>, AiError> {
        if audio.frames() as f64 / audio.sample_rate as f64 > MAX_SECONDS {
            return Err(AiError::Model("audio longer than 20 minutes".into()));
        }
        let mono_input = AudioBuffer {
            sample_rate: audio.sample_rate,
            left: audio
                .left
                .iter()
                .zip(&audio.right)
                .map(|(l, r)| 0.5 * (l + r))
                .collect(),
            right: Vec::new(),
        };
        let mono = if audio.sample_rate == SAMPLE_RATE {
            mono_input.left
        } else {
            let both = AudioBuffer {
                right: mono_input.left.clone(),
                ..mono_input
            };
            resample(&both, SAMPLE_RATE)?.left
        };
        let (frames, onsets) = self.activations(&mono, progress)?;
        Ok(notes_from_activations(frames, onsets, options))
    }
}

/// Instante (s) de un fotograma de salida, como `model_frames_to_time`.
fn frame_time(f: usize) -> f64 {
    let hop = FFT_HOP as f64 / SAMPLE_RATE as f64;
    let window_offset =
        hop * (FRAMES_PER_WINDOW as f64 - WINDOW as f64 / FFT_HOP as f64) + MAGIC_ALIGNMENT_OFFSET;
    f as f64 * hop - window_offset * (f / FRAMES_PER_WINDOW) as f64
}

type Matrix = Vec<[f32; N_PITCHES]>;

/// Ataques inferidos de subidas bruscas de energía (`get_infered_onsets`, n_diff = 2).
fn infer_onsets(onsets: &Matrix, frames: &Matrix) -> Matrix {
    let n = frames.len();
    let mut diff = vec![[0.0f32; N_PITCHES]; n];
    let mut max_diff = 0.0f32;
    for t in 2..n {
        for p in 0..N_PITCHES {
            let d1 = frames[t][p] - frames[t - 1][p];
            let d2 = frames[t][p] - frames[t - 2][p];
            let d = d1.min(d2).max(0.0);
            diff[t][p] = d;
            max_diff = max_diff.max(d);
        }
    }
    let max_onset = onsets
        .iter()
        .flat_map(|r| r.iter())
        .fold(0.0f32, |a, &b| a.max(b));
    let scale = if max_diff > 0.0 {
        max_onset / max_diff
    } else {
        0.0
    };
    onsets
        .iter()
        .zip(&diff)
        .map(|(o, d)| {
            let mut r = [0.0; N_PITCHES];
            for p in 0..N_PITCHES {
                r[p] = o[p].max(d[p] * scale);
            }
            r
        })
        .collect()
}

/// `output_to_notes_polyphonic` con `infer_onsets` y el «truco melodia».
pub fn notes_from_activations(
    mut frames: Matrix,
    mut onsets: Matrix,
    options: &Options,
) -> Vec<DetectedNote> {
    let n = frames.len();
    if n < 3 {
        return Vec::new();
    }
    let lo = options.min_midi.max(MIDI_OFFSET) - MIDI_OFFSET;
    let hi = (options.max_midi.min(MIDI_OFFSET + N_PITCHES as u8 - 1) - MIDI_OFFSET) as usize;
    for t in 0..n {
        for p in (0..lo as usize).chain(hi + 1..N_PITCHES) {
            frames[t][p] = 0.0;
            onsets[t][p] = 0.0;
        }
    }
    let onsets = infer_onsets(&onsets, &frames);
    let fps = SAMPLE_RATE as f64 / FFT_HOP as f64;
    let min_len = (options.min_note_ms / 1000.0 * fps).round() as usize;
    let thresh = options.frame_threshold;

    // Máximos locales estrictos en el tiempo por encima del umbral; de atrás hacia adelante.
    let mut peaks = Vec::new();
    for (t, w) in onsets.windows(3).enumerate() {
        for (p, &v) in w[1].iter().enumerate() {
            if v > w[0][p] && v > w[2][p] && v >= options.onset_threshold {
                peaks.push((t + 1, p));
            }
        }
    }
    peaks.reverse();

    let mut energy = frames.clone();
    let mut out: Vec<(usize, usize, usize, f32)> = Vec::new();
    let mean = |a: usize, b: usize, p: usize| {
        frames[a..b].iter().map(|r| r[p]).sum::<f32>() / (b - a).max(1) as f32
    };
    let clear = |energy: &mut Matrix, t: usize, p: usize| {
        energy[t][p] = 0.0;
        if p + 1 < N_PITCHES {
            energy[t][p + 1] = 0.0;
        }
        if p > 0 {
            energy[t][p - 1] = 0.0;
        }
    };
    for (start, p) in peaks {
        if start >= n - 1 {
            continue;
        }
        let (mut i, mut k) = (start + 1, 0);
        while i < n - 1 && k < ENERGY_TOL {
            if energy[i][p] < thresh {
                k += 1;
            } else {
                k = 0;
            }
            i += 1;
        }
        i -= k;
        if i - start <= min_len {
            continue;
        }
        for t in start..i {
            clear(&mut energy, t, p);
        }
        out.push((start, i, p, mean(start, i, p)));
    }

    // Truco «melodia»: notas sin ataque claro a partir de la energía restante.
    loop {
        let (mut best, mut bt, mut bp) = (0.0f32, 0, 0);
        for (t, row) in energy.iter().enumerate() {
            for (p, &v) in row.iter().enumerate() {
                if v > best {
                    (best, bt, bp) = (v, t, p);
                }
            }
        }
        if best <= thresh {
            break;
        }
        energy[bt][bp] = 0.0;
        let (mut i, mut k) = (bt + 1, 0);
        while i < n - 1 && k < ENERGY_TOL {
            if energy[i][bp] < thresh {
                k += 1;
            } else {
                k = 0;
            }
            clear(&mut energy, i, bp);
            i += 1;
        }
        let end = i - 1 - k;
        let (mut i, mut k) = (bt as isize - 1, 0);
        while i > 0 && k < ENERGY_TOL {
            let iu = i as usize;
            if energy[iu][bp] < thresh {
                k += 1;
            } else {
                k = 0;
            }
            clear(&mut energy, iu, bp);
            i -= 1;
        }
        let start = (i + 1 + k as isize).max(0) as usize;
        if end <= start || end - start <= min_len {
            continue;
        }
        out.push((start, end, bp, mean(start, end, bp)));
    }

    let mut notes: Vec<DetectedNote> = out
        .into_iter()
        .filter(|n| n.3 >= options.min_amplitude)
        .map(|(s, e, p, a)| DetectedNote {
            start_seconds: frame_time(s).max(0.0),
            end_seconds: frame_time(e),
            midi: p as u8 + MIDI_OFFSET,
            amplitude: a,
        })
        .collect();
    notes.sort_by(|a, b| {
        a.start_seconds
            .total_cmp(&b.start_seconds)
            .then(a.midi.cmp(&b.midi))
    });
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tono con armónicos y envolvente de ataque/caída, como un instrumento real.
    fn tone(out: &mut [f32], sr: f32, start: f32, dur: f32, midi: u8) {
        let f = 440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0);
        let (a, b) = ((start * sr) as usize, ((start + dur) * sr) as usize);
        let b = b.min(out.len());
        for (i, s) in out[a..b].iter_mut().enumerate() {
            let t = i as f32 / sr;
            let env = (t / 0.01).min(1.0) * (-2.5 * t).exp();
            let mut v = 0.0;
            for h in 1..=4 {
                v += (std::f32::consts::TAU * f * h as f32 * t).sin() / h as f32;
            }
            *s += 0.3 * env * v;
        }
    }

    fn buffer(samples: Vec<f32>, sr: u32) -> AudioBuffer {
        AudioBuffer {
            sample_rate: sr,
            right: samples.clone(),
            left: samples,
        }
    }

    #[test]
    fn melody_is_transcribed_with_timing() {
        // Do4 Mi4 Sol4 Do5 Sol4, medio segundo cada una, a 44,1 kHz (con remuestreo).
        let sr = 44_100.0;
        let melody = [60u8, 64, 67, 72, 67];
        let mut s = vec![0.0f32; (sr * 3.5) as usize];
        for (i, &m) in melody.iter().enumerate() {
            tone(&mut s, sr, 0.25 + i as f32 * 0.5, 0.48, m);
        }
        let tr = Transcriber::new().unwrap();
        let mut calls = 0;
        let notes = tr
            .transcribe(&buffer(s, 44_100), &Options::default(), &mut |_| {
                calls += 1;
                true
            })
            .unwrap();
        assert!(calls >= 2);
        // Los armónicos aparecen como notas débiles; las fundamentales, fuertes.
        let (strong, weak): (Vec<_>, Vec<_>) = notes.iter().partition(|n| n.amplitude >= 0.5);
        let got: Vec<u8> = strong.iter().map(|n| n.midi).collect();
        assert_eq!(got, melody, "{notes:#?}");
        assert!(weak.iter().all(|n| n.amplitude < 0.45), "{weak:#?}");
        for (i, n) in strong.iter().enumerate() {
            let expected = 0.25 + i as f64 * 0.5;
            assert!(
                (n.start_seconds - expected).abs() < 0.05,
                "nota {i}: {} vs {expected}",
                n.start_seconds
            );
            assert!(n.amplitude > 0.3 && n.amplitude <= 1.0);
        }
    }

    #[test]
    fn chords_and_long_audio_across_windows() {
        // Acorde de La menor que cruza el límite entre ventanas (≈1,64 s) y
        // una nota tardía para comprobar la alineación tras varias ventanas.
        let sr = SAMPLE_RATE as f32;
        let mut s = vec![0.0f32; (sr * 6.0) as usize];
        for m in [57u8, 60, 64] {
            tone(&mut s, sr, 1.2, 1.0, m);
        }
        tone(&mut s, sr, 5.0, 0.6, 69);
        let tr = Transcriber::new().unwrap();
        let options = Options {
            min_amplitude: 0.5,
            ..Options::default()
        };
        let notes = tr
            .transcribe(&buffer(s, SAMPLE_RATE), &options, &mut |_| true)
            .unwrap();
        assert!(notes.iter().all(|n| n.amplitude >= 0.5));
        let chord: Vec<u8> = notes
            .iter()
            .filter(|n| (n.start_seconds - 1.2).abs() < 0.05)
            .map(|n| n.midi)
            .collect();
        assert_eq!(chord, [57, 60, 64], "{notes:#?}");
        assert!(
            notes
                .iter()
                .any(|n| n.midi == 69 && (n.start_seconds - 5.0).abs() < 0.05),
            "{notes:#?}"
        );
        assert!(notes.iter().all(|n| n.end_seconds > n.start_seconds));
    }

    #[test]
    fn silence_and_cancel() {
        let tr = Transcriber::new().unwrap();
        let silent = buffer(vec![0.0; SAMPLE_RATE as usize * 3], SAMPLE_RATE);
        assert!(
            tr.transcribe(&silent, &Options::default(), &mut |_| true)
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            tr.transcribe(&silent, &Options::default(), &mut |_| false),
            Err(AiError::Cancelled)
        ));
    }

    #[test]
    fn frame_times_match_reference() {
        // Valores de basic_pitch.note_creation.model_frames_to_time.
        assert_eq!(frame_time(0), 0.0);
        assert!((frame_time(86) - 0.998458).abs() < 1e-5);
        assert!((frame_time(172) - (172.0 * 256.0 / 22050.0 - 0.010326)).abs() < 1e-5);
    }
}
