//! Análisis musical: tonalidad (perfiles de Krumhansl-Kessler) y tempo
//! (autocorrelación de la envolvente de ataques).
//!
//! Son métodos clásicos, explicables y sin modelos entrenados. Cada resultado
//! incluye confianza y alternativas; la interfaz nunca debe presentarlos como
//! certezas. Funcionan bien con música tonal y pulso estable; pierden
//! precisión con modulaciones frecuentes, rubato o música atonal.

pub mod harmony;
pub mod key;
pub mod melody;
pub mod practice;

use std::sync::Arc;

use accordo_domain::{KeySignature, Mode, NoteEvent};
use rustfft::{FftPlanner, num_complex::Complex32};
use serde::Serialize;

/// Perfiles de Krumhansl y Kessler (1982), índice 0 = tónica.
const MAJOR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Candidato de tonalidad.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyCandidate {
    pub key: KeySignature,
    /// Correlación de Pearson con el perfil (−1..1).
    pub correlation: f64,
    /// Confianza relativa 0..1 (reparto entre candidatos).
    pub confidence: f64,
}

/// Candidato de tempo.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TempoCandidate {
    pub bpm: f64,
    pub confidence: f64,
}

fn pearson(a: &[f64; 12], b: &[f64; 12]) -> f64 {
    let ma = a.iter().sum::<f64>() / 12.0;
    let mb = b.iter().sum::<f64>() / 12.0;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        num += (a[i] - ma) * (b[i] - mb);
        da += (a[i] - ma).powi(2);
        db += (b[i] - mb).powi(2);
    }
    if da == 0.0 || db == 0.0 {
        0.0
    } else {
        num / (da * db).sqrt()
    }
}

/// Armadura (en quintas) de la tónica `pc` (0 = Do) en modo mayor o menor.
fn key_for(pc: usize, minor: bool) -> KeySignature {
    // Posición en la línea de quintas de cada clase de altura, eligiendo la
    // grafía con menos alteraciones (Fa♯/Sol♭ → Sol♭ en mayor, Fa♯ en menor).
    const MAJOR_FIFTHS: [i8; 12] = [0, -5, 2, -3, 4, -1, -6, 1, -4, 3, -2, 5];
    let fifths = if minor {
        MAJOR_FIFTHS[(pc + 3) % 12]
    } else {
        MAJOR_FIFTHS[pc]
    };
    let fifths = if minor && pc == 6 { 3 } else { fifths };
    KeySignature::new(fifths, if minor { Mode::Minor } else { Mode::Major }).expect("valid key")
}

/// Ordena las 24 tonalidades por correlación con un perfil de clases de altura.
pub fn estimate_key(profile: &[f64; 12]) -> Vec<KeyCandidate> {
    let total: f64 = profile.iter().sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(24);
    for tonic in 0..12 {
        for (minor, base) in [(false, &MAJOR), (true, &MINOR)] {
            let mut rotated = [0.0; 12];
            for i in 0..12 {
                rotated[(tonic + i) % 12] = base[i];
            }
            out.push(KeyCandidate {
                key: key_for(tonic, minor),
                correlation: pearson(profile, &rotated),
                confidence: 0.0,
            });
        }
    }
    out.sort_by(|a, b| b.correlation.total_cmp(&a.correlation));
    // Confianza: softmax con temperatura sobre las correlaciones.
    let weights: Vec<f64> = out
        .iter()
        .map(|c| ((c.correlation - out[0].correlation) * 12.0).exp())
        .collect();
    let sum: f64 = weights.iter().sum();
    for (c, w) in out.iter_mut().zip(weights) {
        c.confidence = w / sum;
    }
    out
}

/// Perfil de clases de altura de notas, ponderado por duración.
pub fn notes_profile<'a>(notes: impl IntoIterator<Item = &'a NoteEvent>) -> [f64; 12] {
    let mut p = [0.0; 12];
    for n in notes {
        p[(n.pitch.midi() % 12) as usize] += n.duration.0 as f64;
    }
    p
}

/// Espectros de magnitud (ventana de Hann de 8192 muestras, salto de 4096).
fn spectra(samples: &[f32], mut each: impl FnMut(&[Complex32])) {
    const FRAME: usize = 8192;
    const HOP: usize = 4096;
    if samples.len() < FRAME {
        return;
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(FRAME);
    let window: Vec<f32> = (0..FRAME)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FRAME as f32).cos())
        .collect();
    let mut buf = vec![Complex32::default(); FRAME];
    let mut pos = 0;
    while pos + FRAME <= samples.len() {
        for i in 0..FRAME {
            buf[i] = Complex32::new(samples[pos + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        each(&buf[..FRAME / 2]);
        pos += HOP;
    }
}

/// Desvío de afinación de una grabación respecto a La = 440 Hz, en cents
/// (−50..50): media circular, ponderada por magnitud, de lo que se apartan
/// del semitono más cercano los picos espectrales más fuertes entre 100 Hz y
/// 2 kHz. Una grabación afinada un cuarto de tono alta reparte cada nota
/// entre dos semitonos y confunde la tonalidad si no se compensa.
pub fn tuning_cents(samples: &[f32], sample_rate: u32) -> f64 {
    const FRAME: f64 = 8192.0;
    let bin_hz = sample_rate as f64 / FRAME;
    let (lo, hi) = ((100.0 / bin_hz) as usize, (2000.0 / bin_hz) as usize);
    let (mut re, mut im) = (0.0f64, 0.0f64);
    spectra(samples, |spec| {
        let mag: Vec<f64> = spec.iter().map(|c| c.norm() as f64).collect();
        let mut peaks: Vec<usize> = (lo.max(1)..hi.min(mag.len() - 1))
            .filter(|&k| mag[k] > mag[k - 1] && mag[k] > mag[k + 1])
            .collect();
        peaks.sort_by(|a, b| mag[*b].total_cmp(&mag[*a]));
        for &k in peaks.iter().take(8) {
            // Pico interpolado (parábola sobre la magnitud logarítmica).
            let (a, b, c) = (
                (mag[k - 1] + 1e-9).ln(),
                (mag[k] + 1e-9).ln(),
                (mag[k + 1] + 1e-9).ln(),
            );
            let den = a - 2.0 * b + c;
            let p = if den.abs() > 1e-12 {
                0.5 * (a - c) / den
            } else {
                0.0
            };
            let f = (k as f64 + p) * bin_hz;
            let m = 69.0 + 12.0 * (f / 440.0).log2();
            let d = m - m.round();
            re += mag[k] * (std::f64::consts::TAU * d).cos();
            im += mag[k] * (std::f64::consts::TAU * d).sin();
        }
    });
    if re == 0.0 && im == 0.0 {
        return 0.0;
    }
    im.atan2(re) / std::f64::consts::TAU * 100.0
}

/// Cromagrama total de una señal mono (energía por clase de altura, 55 Hz–5 kHz),
/// compensando el desvío de afinación medido con [`tuning_cents`].
pub fn audio_profile(samples: &[f32], sample_rate: u32) -> [f64; 12] {
    audio_profile_tuned(samples, sample_rate, tuning_cents(samples, sample_rate))
}

/// Cromagrama con un desvío de afinación conocido (cents). Solo cuentan los
/// picos espectrales (las notas) a menos de 40 dB del más fuerte del cuadro:
/// sumar todas las frecuencias aplana el perfil con el ruido y la percusión.
pub fn audio_profile_tuned(samples: &[f32], sample_rate: u32, cents: f64) -> [f64; 12] {
    const FRAME: f64 = 8192.0;
    let mut p = [0.0; 12];
    let bin_hz = sample_rate as f64 / FRAME;
    let lo = ((55.0 / bin_hz).ceil() as usize).max(1);
    let hi = ((5000.0 / bin_hz) as usize).min(FRAME as usize / 2 - 1);
    spectra(samples, |spec| {
        let mag: Vec<f64> = spec.iter().map(|c| c.norm() as f64).collect();
        let top = mag[lo..hi].iter().cloned().fold(0.0, f64::max);
        if top <= 0.0 {
            return;
        }
        let floor = top * 0.01;
        for k in lo..hi {
            if mag[k] > floor && mag[k] > mag[k - 1] && mag[k] >= mag[k + 1] {
                let freq = k as f64 * bin_hz;
                let midi = 69.0 + 12.0 * (freq / 440.0).log2() - cents / 100.0;
                let pc = (midi.round() as i64).rem_euclid(12) as usize;
                p[pc] += mag[k];
            }
        }
    });
    p
}

/// Envolvente de ataques (flujo espectral positivo) con su tasa en Hz.
fn onset_envelope(samples: &[f32], sample_rate: u32) -> (Vec<f64>, f64) {
    const FRAME: usize = 2048;
    const HOP: usize = 512;
    let fft: Arc<dyn rustfft::Fft<f32>> = FftPlanner::<f32>::new().plan_fft_forward(FRAME);
    let window: Vec<f32> = (0..FRAME)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FRAME as f32).cos())
        .collect();
    let mut buf = vec![Complex32::default(); FRAME];
    let mut prev = vec![0.0f32; FRAME / 2];
    let mut env = Vec::new();
    let mut pos = 0;
    while pos + FRAME <= samples.len() {
        for i in 0..FRAME {
            buf[i] = Complex32::new(samples[pos + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        let mut flux = 0.0f64;
        for k in 1..FRAME / 2 {
            let mag = (1.0 + 100.0 * buf[k].norm()).ln();
            flux += (mag - prev[k]).max(0.0) as f64;
            prev[k] = mag;
        }
        env.push(flux);
        pos += HOP;
    }
    // Quitar la media local para dejar solo los picos.
    let mean = env.iter().sum::<f64>() / env.len().max(1) as f64;
    for v in &mut env {
        *v = (*v - mean).max(0.0);
    }
    (env, sample_rate as f64 / HOP as f64)
}

/// Estima el tempo entre 60 y 200 BPM. Devuelve candidatos ordenados.
pub fn estimate_tempo(samples: &[f32], sample_rate: u32) -> Vec<TempoCandidate> {
    let (env, rate) = onset_envelope(samples, sample_rate);
    if env.len() < (rate * 4.0) as usize {
        return Vec::new(); // menos de ~4 s: no hay base suficiente
    }
    let lag_for = |bpm: f64| rate * 60.0 / bpm;
    let (min_lag, max_lag) = (
        lag_for(200.0).floor() as usize,
        lag_for(60.0).ceil() as usize,
    );
    let autocorr = |lag: usize| -> f64 {
        env.iter().zip(&env[lag..]).map(|(a, b)| a * b).sum::<f64>() / (env.len() - lag) as f64
    };
    let mut scores: Vec<(f64, f64)> = Vec::new();
    for lag in min_lag..=max_lag.min(env.len() / 2) {
        // Sumar armónicos del periodo refuerza el pulso real frente a subdivisiones.
        let s = autocorr(lag) + 0.5 * autocorr(lag * 2).max(0.0);
        let bpm = rate * 60.0 / lag as f64;
        // Preferencia suave por tempos moderados (centro 110 BPM).
        let prior = (-((bpm / 110.0).log2().powi(2)) / (2.0 * 0.9f64.powi(2))).exp();
        scores.push((bpm, s * prior));
    }
    // Picos locales.
    let mut peaks: Vec<(f64, f64)> = (1..scores.len().saturating_sub(1))
        .filter(|&i| {
            scores[i].1 >= scores[i - 1].1 && scores[i].1 >= scores[i + 1].1 && scores[i].1 > 0.0
        })
        .map(|i| {
            // Interpolación parabólica para afinar el BPM.
            let (a, b, c) = (scores[i - 1].1, scores[i].1, scores[i + 1].1);
            let d = (a - c) / (2.0 * (a - 2.0 * b + c)).min(-1e-12);
            // Los índices crecen con el retardo: el vértice está en i + d.
            let lag = rate * 60.0 / scores[i].0 + d.clamp(-0.5, 0.5);
            (rate * 60.0 / lag, b)
        })
        .collect();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    peaks.truncate(3);
    let total: f64 = peaks.iter().map(|p| p.1).sum();
    peaks
        .into_iter()
        .map(|(bpm, s)| TempoCandidate {
            bpm: (bpm * 10.0).round() / 10.0,
            confidence: if total > 0.0 { s / total } else { 0.0 },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use accordo_domain::{SpelledPitch, Step, Tick};

    fn n(start: u64, dur: u64, step: Step, alter: i8, oct: i8) -> NoteEvent {
        NoteEvent::new(
            Tick(start),
            Tick(dur),
            SpelledPitch::new(step, alter, oct).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn key_from_notes() {
        // Escala y arpegios de Sol mayor con la tónica reforzada.
        let notes = [
            n(0, 1920, Step::G, 0, 4),
            n(0, 480, Step::A, 0, 4),
            n(0, 480, Step::B, 0, 4),
            n(0, 480, Step::C, 0, 5),
            n(0, 960, Step::D, 0, 5),
            n(0, 480, Step::E, 0, 5),
            n(0, 480, Step::F, 1, 5),
            n(0, 1920, Step::G, 0, 5),
            n(0, 960, Step::B, 0, 4),
            n(0, 960, Step::D, 0, 4),
        ];
        let c = estimate_key(&notes_profile(&notes));
        assert_eq!(c[0].key, KeySignature::new(1, Mode::Major).unwrap());
        assert!(c[0].confidence > c[1].confidence);
        assert_eq!(c.len(), 24);
        // La menor armónica (sensible Sol♯) gana a Do mayor.
        let am = [
            n(0, 1920, Step::A, 0, 4),
            n(0, 960, Step::C, 0, 5),
            n(0, 960, Step::E, 0, 5),
            n(0, 960, Step::G, 1, 4),
            n(0, 480, Step::B, 0, 4),
            n(0, 480, Step::D, 0, 5),
            n(0, 1920, Step::A, 0, 3),
        ];
        assert_eq!(
            estimate_key(&notes_profile(&am))[0].key,
            KeySignature::new(0, Mode::Minor).unwrap()
        );
        assert!(estimate_key(&[0.0; 12]).is_empty());
    }

    #[test]
    fn key_spellings() {
        assert_eq!(key_for(6, false).fifths, -6, "Sol♭ mayor");
        assert_eq!(key_for(6, true).fifths, 3, "Fa♯ menor");
        assert_eq!(key_for(4, true).fifths, 1, "Mi menor");
        assert_eq!(key_for(10, false).fifths, -2, "Si♭ mayor");
    }

    fn tone(freqs: &[f64], seconds: f64, sr: u32) -> Vec<f32> {
        (0..(seconds * sr as f64) as usize)
            .map(|i| {
                freqs
                    .iter()
                    .map(|f| (std::f64::consts::TAU * f * i as f64 / sr as f64).sin())
                    .sum::<f64>() as f32
                    * 0.2
            })
            .collect()
    }

    #[test]
    fn detuned_recording_keeps_its_key_and_reports_the_tuning() {
        // Acordes de La menor (La-Do-Mi, Re-Fa-La, Mi-Sol♯-Si) afinados casi
        // medio semitono alto con vibrato: cada nota suena a +38 y +58 cents.
        let sr = 22_050u32;
        let mut x = Vec::new();
        for chord in [[57u8, 60, 64], [62, 65, 69], [64, 68, 71], [57, 60, 64]] {
            for i in 0..sr as usize {
                let t = i as f64 / sr as f64;
                let v: f64 = chord
                    .iter()
                    .flat_map(|&m| [38.0, 58.0].map(move |c| (m, c)))
                    .map(|(m, c)| {
                        let f = 440.0 * 2f64.powf((m as f64 - 69.0) / 12.0 + c / 1200.0);
                        (std::f64::consts::TAU * f * t).sin()
                    })
                    .sum();
                x.push((v * 0.1) as f32);
            }
        }
        let cents = tuning_cents(&x, sr);
        assert!((cents - 48.0).abs() < 8.0, "{cents}");
        let k = estimate_key(&audio_profile(&x, sr));
        assert_eq!(
            k[0].key,
            KeySignature::new(0, Mode::Minor).unwrap(),
            "{:?}",
            &k[..3]
        );
        // Sin compensar, cada nota se reparte entre su semitono y el siguiente.
        let raw = audio_profile_tuned(&x, sr, 0.0);
        let tuned = audio_profile(&x, sr);
        let pcs = [9usize, 0, 4, 2, 5, 8, 11];
        let share = |p: &[f64; 12]| pcs.iter().map(|&i| p[i]).sum::<f64>() / p.iter().sum::<f64>();
        // (0,73 frente a 0,67 al escribir la prueba.)
        assert!(
            share(&tuned) > share(&raw) + 0.04,
            "{} {}",
            share(&tuned),
            share(&raw)
        );
    }

    #[test]
    fn key_from_audio() {
        // Progresión I–IV–V–I en Re mayor sintetizada.
        let hz = |m: f64| 440.0 * 2f64.powf((m - 69.0) / 12.0);
        let mut s = Vec::new();
        for chord in [
            [62.0, 66.0, 69.0],
            [67.0, 71.0, 74.0],
            [69.0, 73.0, 76.0],
            [62.0, 66.0, 69.0],
        ] {
            s.extend(tone(&chord.map(hz), 1.0, 22_050));
        }
        let c = estimate_key(&audio_profile(&s, 22_050));
        assert_eq!(
            c[0].key,
            KeySignature::new(2, Mode::Major).unwrap(),
            "{:?}",
            &c[..3]
        );
    }

    fn clicks(bpm: f64, seconds: f64, sr: u32) -> Vec<f32> {
        let mut s = vec![0.0f32; (seconds * sr as f64) as usize];
        let period = 60.0 / bpm * sr as f64;
        let mut t = 0.0;
        while (t as usize) < s.len() {
            for k in 0..400.min(s.len() - t as usize) {
                s[t as usize + k] += ((k as f32) * 0.3).sin() * (-(k as f32) / 80.0).exp();
            }
            t += period;
        }
        s
    }

    #[test]
    fn tempo_from_clicks() {
        for bpm in [92.0, 120.0, 140.0] {
            let c = estimate_tempo(&clicks(bpm, 16.0, 44_100), 44_100);
            assert!(
                (c[0].bpm - bpm).abs() < 2.0,
                "esperado {bpm}, obtenido {:?}",
                c
            );
        }
        assert!(
            estimate_tempo(&clicks(120.0, 2.0, 44_100), 44_100).is_empty(),
            "muy corto"
        );
    }
}
