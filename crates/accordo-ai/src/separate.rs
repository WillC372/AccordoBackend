//! Separación de fuentes con Spleeter 4stems (Deezer, MIT), ejecutado en la
//! CPU con tract: voz, batería, bajo y otros, o voz y acompañamiento (la suma
//! de los otros tres).
//!
//! Se procesa por segmentos de ≈12 s (STFT, red, máscaras y STFT inversa por
//! segmento), así que la memoria no crece con el espectrograma completo.
//!
//! Límites: por encima de ≈11 kHz las máscaras son cero, como en Spleeter,
//! así que todas las pistas pierden el extremo agudo; quedan restos de unas
//! fuentes en otras («sangrado»), sobre todo entre bajo y otros instrumentos
//! graves, y entre voz y vientos o cuerdas solistas.

use std::sync::Arc;

use accordo_audio::{AudioBuffer, resample::resample};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use tract_onnx::prelude::*;

use crate::AiError;

const MODEL: &[u8] = include_bytes!("../models/spleeter-4stems/spleeter-4stems.onnx");

/// Fuentes del modelo, en el orden de sus salidas.
pub const SOURCES: [&str; 4] = ["vocals", "drums", "bass", "other"];
pub const SAMPLE_RATE: u32 = 44_100;
const N_FFT: usize = 4096;
const HOP: usize = 1024;
const BINS: usize = N_FFT / 2 + 1;
/// Bins que ve la red (≈11 kHz) y fotogramas por segmento.
const F: usize = 1024;
const T: usize = 512;
const EPSILON: f32 = 1e-10;
/// Factor de Spleeter para la suma de ventanas de Hann al 75 % de solapamiento.
const WINDOW_COMPENSATION: f32 = 2.0 / 3.0;
/// Duración máxima aceptada.
pub const MAX_SECONDS: f64 = 20.0 * 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// «vocals» y «accompaniment».
    VocalsAccompaniment,
    /// «vocals», «drums», «bass» y «other».
    FourStems,
}

pub struct Stem {
    /// Nombre de la fuente («vocals», «accompaniment», «drums»…).
    pub name: &'static str,
    pub audio: AudioBuffer,
}

pub struct Separator {
    model: Arc<TypedRunnableModel>,
    fft: Arc<dyn Fft<f32>>,
    ifft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
}

impl Separator {
    pub fn new() -> Result<Self, AiError> {
        let model = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(MODEL))?
            .with_input_fact(0, f32::fact([1, 2, T, F]).into())?
            .into_optimized()?
            .into_runnable()?;
        let mut planner = FftPlanner::new();
        let window = (0..N_FFT)
            .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / N_FFT as f32).cos())
            .collect();
        Ok(Self {
            model,
            fft: planner.plan_fft_forward(N_FFT),
            ifft: planner.plan_fft_inverse(N_FFT),
            window,
        })
    }

    /// Señal con un marco de ceros delante (si `lead`) y relleno al final para
    /// que quepan fotogramas completos, como la STFT de Spleeter.
    fn pad(x: &[f32], lead: bool) -> (Vec<f32>, usize) {
        let mut padded = vec![0.0f32; if lead { N_FFT } else { 0 }];
        padded.extend_from_slice(x);
        let frames = padded.len().div_ceil(HOP);
        padded.resize((frames - 1) * HOP + N_FFT, 0.0);
        (padded, frames)
    }

    fn frame_fft(&self, padded: &[f32], i: usize) -> Vec<Complex32> {
        let mut buf: Vec<Complex32> = padded[i * HOP..i * HOP + N_FFT]
            .iter()
            .zip(&self.window)
            .map(|(s, w)| Complex32::new(s * w, 0.0))
            .collect();
        self.fft.process(&mut buf);
        buf.truncate(BINS);
        buf
    }

    /// irfft × ventana de un fotograma, sumado en `out` (solapar y sumar).
    fn add_frame(&self, frame: &[Complex32], out: &mut [f32], i: usize, buf: &mut [Complex32]) {
        buf[..BINS].copy_from_slice(frame);
        for k in 1..N_FFT - BINS + 1 {
            buf[N_FFT - k] = frame[k].conj();
        }
        buf[0].im = 0.0;
        buf[BINS - 1].im = 0.0;
        self.ifft.process(buf);
        for (n, c) in buf.iter().enumerate() {
            out[i * HOP + n] += c.re / N_FFT as f32 * self.window[n] * WINDOW_COMPENSATION;
        }
    }

    /// Separa un búfer (cualquier frecuencia) a 44,1 kHz.
    /// `progress` recibe 0..1 y devuelve `false` para cancelar.
    pub fn separate(
        &self,
        audio: &AudioBuffer,
        mode: Mode,
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Vec<Stem>, AiError> {
        self.separate_with(audio, mode, progress, true)
    }

    /// `lead = false` reproduce el grafo publicado en 2019 (`model.meta`), que
    /// no antepone el marco de ceros; solo sirve para compararse con él.
    #[doc(hidden)]
    pub fn separate_with(
        &self,
        audio: &AudioBuffer,
        mode: Mode,
        progress: &mut dyn FnMut(f32) -> bool,
        lead: bool,
    ) -> Result<Vec<Stem>, AiError> {
        if audio.frames() as f64 / audio.sample_rate as f64 > MAX_SECONDS {
            return Err(AiError::Model("audio longer than 20 minutes".into()));
        }
        let input = if audio.sample_rate == SAMPLE_RATE {
            audio.clone()
        } else {
            resample(audio, SAMPLE_RATE)?
        };
        let len = input.frames();
        let (left, frames) = Self::pad(&input.left, lead);
        let (right, _) = Self::pad(&input.right, lead);
        let channels = [left, right];
        // Grupos de fuentes por pista de salida.
        let groups: &[(&'static str, &[usize])] = match mode {
            Mode::VocalsAccompaniment => &[("vocals", &[0]), ("accompaniment", &[1, 2, 3])],
            Mode::FourStems => &[
                ("vocals", &[0]),
                ("drums", &[1]),
                ("bass", &[2]),
                ("other", &[3]),
            ],
        };
        let out_len = channels[0].len();
        let mut outs = vec![[vec![0.0f32; out_len], vec![0.0f32; out_len]]; groups.len()];
        let mut buf = vec![Complex32::new(0.0, 0.0); N_FFT];
        let segments = frames.div_ceil(T);
        let n_src = SOURCES.len() as f32;
        for s in 0..segments {
            if !progress(s as f32 / segments as f32) {
                return Err(AiError::Cancelled);
            }
            let range = s * T..((s + 1) * T).min(frames);
            let specs: Vec<Vec<Vec<Complex32>>> = channels
                .iter()
                .map(|ch| range.clone().map(|i| self.frame_fft(ch, i)).collect())
                .collect();
            let mut x = tract_ndarray::Array4::<f32>::zeros((1, 2, T, F));
            for (c, spec) in specs.iter().enumerate() {
                for (t, frame) in spec.iter().enumerate() {
                    for f in 0..F {
                        x[[0, c, t, f]] = frame[f].norm();
                    }
                }
            }
            let out = self.model.run(tvec!(x.into_tensor().into()))?;
            let views = out
                .iter()
                .map(|o| o.to_plain_array_view::<f32>())
                .collect::<Result<Vec<_>, _>>()?;
            let mut masked = vec![Complex32::new(0.0, 0.0); BINS];
            for (c, spec) in specs.iter().enumerate() {
                for (t, frame) in spec.iter().enumerate() {
                    for (g, (_, members)) in groups.iter().enumerate() {
                        for f in 0..F {
                            let mut sum = EPSILON;
                            let mut mine = 0.0;
                            for (k, v) in views.iter().enumerate() {
                                let e = v[[0, c, t, f]].powi(2);
                                sum += e;
                                if members.contains(&k) {
                                    mine += e + EPSILON / n_src;
                                }
                            }
                            masked[f] = frame[f] * (mine / sum);
                        }
                        // Extensión con ceros por encima de F, como Spleeter.
                        masked[F..].fill(Complex32::new(0.0, 0.0));
                        self.add_frame(&masked, &mut outs[g][c], range.start + t, &mut buf);
                    }
                }
            }
        }
        progress(1.0);
        let lead_len = if lead { N_FFT } else { 0 };
        Ok(groups
            .iter()
            .zip(outs)
            .map(|((name, _), [mut l, mut r])| {
                l.drain(..lead_len);
                r.drain(..lead_len);
                l.resize(len, 0.0);
                r.resize(len, 0.0);
                Stem {
                    name,
                    audio: AudioBuffer {
                        sample_rate: SAMPLE_RATE,
                        left: l,
                        right: r,
                    },
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn stft_roundtrip_is_exact() {
        let sep = Separator::new().unwrap();
        let x: Vec<f32> = (0..30_000)
            .map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5)
            .collect();
        let (padded, frames) = Separator::pad(&x, true);
        let mut out = vec![0.0f32; padded.len()];
        let mut buf = vec![Complex32::new(0.0, 0.0); N_FFT];
        for i in 0..frames {
            let frame = sep.frame_fft(&padded, i);
            sep.add_frame(&frame, &mut out, i, &mut buf);
        }
        let err = x
            .iter()
            .zip(&out[N_FFT..])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-4, "{err}");
    }

    #[test]
    fn separates_voice_like_signal_from_accompaniment() {
        // «Voz»: armónicos con vibrato y formante; «acompañamiento»: acorde
        // grave con pulsos. La energía de cada fuente debe ir sobre todo a su pista.
        let sr = SAMPLE_RATE as f32;
        let n = (sr * 6.0) as usize;
        let (mut voice, mut chords) = (vec![0.0f32; n], vec![0.0f32; n]);
        let mut phase = 0.0f32;
        for i in 0..n {
            let t = i as f32 / sr;
            let f0 = 220.0 * (1.0 + 0.012 * (std::f32::consts::TAU * 5.5 * t).sin());
            phase += std::f32::consts::TAU * f0 / sr;
            voice[i] = (1..16)
                .map(|k| {
                    (k as f32 * phase).sin() * (-((k as f32 * f0 - 700.0) / 600.0).powi(2)).exp()
                })
                .sum::<f32>()
                * 0.15;
            let gate = if (t * 2.0).fract() < 0.5 { 1.0 } else { 0.4 };
            chords[i] = [110.0f32, 138.6, 164.8]
                .iter()
                .map(|f| (std::f32::consts::TAU * f * t).sin())
                .sum::<f32>()
                * 0.08
                * gate;
        }
        let mix: Vec<f32> = voice.iter().zip(&chords).map(|(a, b)| a + b).collect();
        let buf = AudioBuffer {
            sample_rate: SAMPLE_RATE,
            left: mix.clone(),
            right: mix,
        };
        let sep = Separator::new().unwrap();
        let mut calls = 0;
        let stems = sep
            .separate(&buf, Mode::VocalsAccompaniment, &mut |_| {
                calls += 1;
                true
            })
            .unwrap();
        assert!(calls >= 2);
        assert_eq!(stems.len(), 2);
        assert_eq!((stems[0].name, stems[1].name), ("vocals", "accompaniment"));
        let (vocals, accompaniment) = (&stems[0].audio, &stems[1].audio);
        assert_eq!(vocals.frames(), n);
        // Correlación de cada pista con su fuente.
        let corr = |a: &[f32], b: &[f32]| {
            let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
            dot / (a.iter().map(|x| x * x).sum::<f32>().sqrt()
                * b.iter().map(|x| x * x).sum::<f32>().sqrt())
        };
        let cv = corr(&vocals.left, &voice);
        let ca = corr(&accompaniment.left, &chords);
        assert!(cv > 0.8, "voz {cv}");
        assert!(ca > 0.8, "acompañamiento {ca}");
        assert!(rms(&vocals.left) > 0.0 && rms(&accompaniment.left) > 0.0);
        // En cuatro pistas, la suma de las cuatro reconstruye la mezcla por
        // debajo de ≈11 kHz (las máscaras suman 1).
        let four = sep.separate(&buf, Mode::FourStems, &mut |_| true).unwrap();
        let names: Vec<&str> = four.iter().map(|s| s.name).collect();
        assert_eq!(names, SOURCES);
        let sum: Vec<f32> = (0..n)
            .map(|i| four.iter().map(|s| s.audio.left[i]).sum())
            .collect();
        assert!(corr(&sum, &buf.left) > 0.99, "{}", corr(&sum, &buf.left));
        assert!(matches!(
            sep.separate(&buf, Mode::FourStems, &mut |_| false),
            Err(AiError::Cancelled)
        ));
    }
}
