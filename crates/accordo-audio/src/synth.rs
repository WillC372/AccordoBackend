//! Sintetizador básico para reproducir partes escritas.
//!
//! Es un sonido provisional (no imita instrumentos reales): una forma de onda
//! aditiva y una envolvente por familia. Cada muestra se calcula a partir del
//! tiempo transcurrido desde el inicio de la nota, sin estado entre bloques:
//! no reserva memoria y es exacto al saltar a cualquier posición.

use std::f32::consts::TAU;

/// Timbre provisional por familia de instrumento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timbre {
    /// Cuerda pulsada (guitarra, charango, arpa): ataque inmediato, decaimiento.
    Pluck,
    /// Viento (flautas, quena, zampoñas, voz): ataque suave, sostenido.
    Wind,
    /// Teclado percutido (piano): ataque rápido, decaimiento lento.
    Keys,
    /// Cuerda frotada (violín, violonchelo): ataque lento, rico en armónicos.
    Bowed,
    /// Metal: brillante, ataque medio.
    Brass,
    /// Percusión: ruido corto.
    Percussive,
}

/// Nota preparada a la frecuencia del motor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SynthNote {
    pub start: u64,
    pub length: u64,
    pub freq: f32,
    /// 0..=1
    pub velocity: f32,
}

struct Shape {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    harmonics: &'static [f32],
}

impl Timbre {
    fn shape(self) -> Shape {
        match self {
            Timbre::Pluck => Shape {
                attack: 0.003,
                decay: 0.9,
                sustain: 0.0,
                release: 0.08,
                harmonics: &[1.0, 0.5, 0.33, 0.2, 0.1],
            },
            Timbre::Wind => Shape {
                attack: 0.06,
                decay: 0.1,
                sustain: 0.85,
                release: 0.12,
                harmonics: &[1.0, 0.18, 0.06],
            },
            Timbre::Keys => Shape {
                attack: 0.004,
                decay: 1.6,
                sustain: 0.15,
                release: 0.25,
                harmonics: &[1.0, 0.4, 0.15, 0.08],
            },
            Timbre::Bowed => Shape {
                attack: 0.09,
                decay: 0.2,
                sustain: 0.8,
                release: 0.18,
                harmonics: &[1.0, 0.5, 0.33, 0.25, 0.2, 0.16],
            },
            Timbre::Brass => Shape {
                attack: 0.03,
                decay: 0.15,
                sustain: 0.75,
                release: 0.12,
                harmonics: &[1.0, 0.7, 0.5, 0.35, 0.2],
            },
            Timbre::Percussive => Shape {
                attack: 0.001,
                decay: 0.12,
                sustain: 0.0,
                release: 0.05,
                harmonics: &[],
            },
        }
    }

    /// Duración del sonido tras el final de la nota, en segundos.
    pub fn release_seconds(self) -> f32 {
        self.shape().release
    }
}

fn envelope(s: &Shape, t: f32, held: f32) -> f32 {
    let level = |t: f32| {
        if t < s.attack {
            t / s.attack
        } else {
            let d = (t - s.attack) / s.decay.max(1e-3);
            s.sustain + (1.0 - s.sustain) * (-3.0 * d).exp()
        }
    };
    if t < held {
        level(t)
    } else {
        let r = (t - held) / s.release.max(1e-3);
        if r >= 1.0 {
            0.0
        } else {
            level(held) * (1.0 - r)
        }
    }
}

/// Ruido determinista a partir de un índice (sin estado).
fn noise(i: u64) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    (x as u32 as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Suma una nota en `out` (mono) para las muestras [`pos`, `pos + out.len()`).
pub fn render_note(note: &SynthNote, timbre: Timbre, sample_rate: u32, pos: u64, out: &mut [f32]) {
    let n = out.len();
    render_with(note, timbre, sample_rate, pos, n, |i, v| out[i] += v);
}

/// Muestras totales que ocupa la nota, incluido el release.
pub fn note_span(note: &SynthNote, timbre: Timbre, sample_rate: u32) -> u64 {
    note.length + (timbre.shape().release * sample_rate as f32) as u64 + 1
}

/// Núcleo de síntesis: llama a `add(índice_en_bloque, valor)` por muestra.
pub fn render_with(
    note: &SynthNote,
    timbre: Timbre,
    sample_rate: u32,
    pos: u64,
    len: usize,
    mut add: impl FnMut(usize, f32),
) {
    let s = timbre.shape();
    let sr = sample_rate as f32;
    let held = note.length as f32 / sr;
    let total = note_span(note, timbre, sample_rate);
    let from = pos.max(note.start);
    let to = (pos + len as u64).min(note.start + total);
    if from >= to {
        return;
    }
    let norm: f32 = s.harmonics.iter().sum::<f32>().max(1.0);
    let amp = 0.3 * note.velocity / norm;
    for frame in from..to {
        let i = frame - note.start;
        let t = i as f32 / sr;
        let env = envelope(&s, t, held);
        if env <= 0.0 {
            continue;
        }
        let v = if s.harmonics.is_empty() {
            noise(i) * 2.0
        } else {
            let phase = (note.freq as f64 * i as f64 / sample_rate as f64).fract() as f32;
            let mut acc = 0.0;
            for (k, h) in s.harmonics.iter().enumerate() {
                let p = (phase * (k + 1) as f32).fract();
                if note.freq * (k + 1) as f32 >= sr * 0.45 {
                    break;
                }
                acc += h * (TAU * p).sin();
            }
            acc
        };
        add((frame - pos) as usize, v * env * amp);
    }
}

/// Frecuencia de una nota MIDI (La4 = 440 Hz).
pub fn midi_to_freq(midi: u8) -> f32 {
    440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(timbre: Timbre, freq: f32, seconds: f32) -> Vec<f32> {
        let sr = 48_000;
        let note = SynthNote {
            start: 0,
            length: (seconds * sr as f32) as u64,
            freq,
            velocity: 1.0,
        };
        let mut out = vec![0.0; (seconds * 2.0 * sr as f32) as usize];
        render_note(&note, timbre, sr, 0, &mut out);
        out
    }

    #[test]
    fn pitch_is_correct() {
        let out = rendered(Timbre::Wind, 440.0, 1.0);
        let seg = &out[4_800..43_200];
        let crossings = seg.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let f = crossings as f32 * 48_000.0 / seg.len() as f32;
        assert!((f - 440.0).abs() < 3.0, "{f}");
        assert!((midi_to_freq(69) - 440.0).abs() < 1e-3);
        assert!((midi_to_freq(60) - 261.63).abs() < 0.01);
    }

    #[test]
    fn releases_and_stays_bounded() {
        for timbre in [
            Timbre::Pluck,
            Timbre::Wind,
            Timbre::Keys,
            Timbre::Bowed,
            Timbre::Brass,
            Timbre::Percussive,
        ] {
            let out = rendered(timbre, 220.0, 0.5);
            let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.01 && peak <= 0.65, "{timbre:?} pico {peak}");
            // Pasado el release, silencio absoluto.
            let tail_start = ((0.5 + timbre.release_seconds()) * 48_000.0) as usize + 2;
            assert!(out[tail_start..].iter().all(|&s| s == 0.0), "{timbre:?}");
        }
    }

    #[test]
    fn block_rendering_matches_full_rendering() {
        let note = SynthNote {
            start: 1_000,
            length: 9_000,
            freq: 330.0,
            velocity: 0.8,
        };
        let mut full = vec![0.0; 20_000];
        render_note(&note, Timbre::Keys, 48_000, 0, &mut full);
        let mut blocks = vec![0.0; 20_000];
        for (b, chunk) in blocks.chunks_mut(512).enumerate() {
            render_note(&note, Timbre::Keys, 48_000, (b * 512) as u64, chunk);
        }
        assert_eq!(full, blocks, "sin estado: igual en bloques que de una vez");
        assert!(full[..1_000].iter().all(|&s| s == 0.0));
    }
}
