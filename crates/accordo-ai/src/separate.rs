//! Separación de fuentes en voz y acompañamiento con Spleeter 2stems (Deezer,
//! MIT), ejecutado en la CPU con tract.
//!
//! Límites: solo dos pistas (voz y todo lo demás); por encima de ≈11 kHz las
//! máscaras son cero, como en Spleeter, así que ambas pistas pierden el
//! extremo agudo; con voces muy procesadas o instrumentos que imitan la voz
//! quedan restos («sangrado») en ambas pistas.

use std::sync::Arc;

use accordo_audio::{AudioBuffer, resample::resample};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use tract_onnx::prelude::*;

use crate::AiError;

const MODEL: &[u8] = include_bytes!("../models/spleeter-2stems/spleeter-2stems.onnx");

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

pub struct Stems {
    pub vocals: AudioBuffer,
    pub accompaniment: AudioBuffer,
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

    /// STFT de un canal como en Spleeter: un marco de ceros delante (si `lead`)
    /// y relleno al final.
    fn stft(&self, x: &[f32], lead: bool) -> Vec<Vec<Complex32>> {
        let mut padded = vec![0.0f32; if lead { N_FFT } else { 0 }];
        padded.extend_from_slice(x);
        let frames = padded.len().div_ceil(HOP);
        padded.resize((frames - 1) * HOP + N_FFT, 0.0);
        (0..frames)
            .map(|i| {
                let mut buf: Vec<Complex32> = padded[i * HOP..i * HOP + N_FFT]
                    .iter()
                    .zip(&self.window)
                    .map(|(s, w)| Complex32::new(s * w, 0.0))
                    .collect();
                self.fft.process(&mut buf);
                buf.truncate(BINS);
                buf
            })
            .collect()
    }

    /// STFT inversa (irfft × ventana, solapar y sumar) recortada a `len` muestras.
    fn istft(&self, spec: &[Vec<Complex32>], len: usize, lead: bool) -> Vec<f32> {
        let mut out = vec![0.0f32; (spec.len() - 1) * HOP + N_FFT];
        let mut buf = vec![Complex32::new(0.0, 0.0); N_FFT];
        for (i, frame) in spec.iter().enumerate() {
            buf[..BINS].copy_from_slice(frame);
            for k in 1..N_FFT - BINS + 1 {
                buf[N_FFT - k] = frame[k].conj();
            }
            buf[0].im = 0.0;
            buf[BINS - 1].im = 0.0;
            self.ifft.process(&mut buf);
            for (n, c) in buf.iter().enumerate() {
                out[i * HOP + n] += c.re / N_FFT as f32 * self.window[n] * WINDOW_COMPENSATION;
            }
        }
        if lead {
            out.drain(..N_FFT);
        }
        out.resize(len, 0.0);
        out
    }

    /// Separa un búfer (cualquier frecuencia) en voz y acompañamiento, a 44,1 kHz.
    /// `progress` recibe 0..1 y devuelve `false` para cancelar.
    pub fn separate(
        &self,
        audio: &AudioBuffer,
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Stems, AiError> {
        self.separate_with(audio, progress, true)
    }

    /// `lead = false` reproduce el grafo publicado en 2019 (`model.meta`), que
    /// no antepone el marco de ceros; solo sirve para compararse con él.
    #[doc(hidden)]
    pub fn separate_with(
        &self,
        audio: &AudioBuffer,
        progress: &mut dyn FnMut(f32) -> bool,
        lead: bool,
    ) -> Result<Stems, AiError> {
        if audio.frames() as f64 / audio.sample_rate as f64 > MAX_SECONDS {
            return Err(AiError::Model("audio longer than 20 minutes".into()));
        }
        let input = if audio.sample_rate == SAMPLE_RATE {
            audio.clone()
        } else {
            resample(audio, SAMPLE_RATE)?
        };
        let len = input.frames();
        let stfts = [self.stft(&input.left, lead), self.stft(&input.right, lead)];
        let frames = stfts[0].len();
        let segments = frames.div_ceil(T);
        // Máscaras por instrumento: [canal][fotograma][bin < F].
        let mut masks = [
            vec![vec![[0.0f32; F]; frames]; 2],
            vec![vec![[0.0f32; F]; frames]; 2],
        ];
        for s in 0..segments {
            if !progress(s as f32 / segments as f32) {
                return Err(AiError::Cancelled);
            }
            let mut x = tract_ndarray::Array4::<f32>::zeros((1, 2, T, F));
            for (c, stft) in stfts.iter().enumerate() {
                for t in 0..T {
                    let Some(frame) = stft.get(s * T + t) else {
                        break;
                    };
                    for f in 0..F {
                        x[[0, c, t, f]] = frame[f].norm();
                    }
                }
            }
            let out = self.model.run(tvec!(x.into_tensor().into()))?;
            let v = out[0].to_plain_array_view::<f32>()?;
            let a = out[1].to_plain_array_view::<f32>()?;
            for c in 0..2 {
                for t in 0..T {
                    let ft = s * T + t;
                    if ft >= frames {
                        break;
                    }
                    for f in 0..F {
                        let (vv, aa) = (v[[0, c, t, f]].powi(2), a[[0, c, t, f]].powi(2));
                        let sum = vv + aa + EPSILON;
                        masks[0][c][ft][f] = (vv + EPSILON / 2.0) / sum;
                        masks[1][c][ft][f] = (aa + EPSILON / 2.0) / sum;
                    }
                }
            }
        }
        progress(1.0);
        let render = |m: &Vec<Vec<[f32; F]>>, c: usize| {
            let spec: Vec<Vec<Complex32>> = stfts[c]
                .iter()
                .zip(&m[c])
                .map(|(frame, mask)| {
                    frame
                        .iter()
                        .enumerate()
                        // Extensión con ceros por encima de F, como Spleeter 2stems.
                        .map(|(f, z)| {
                            if f < F {
                                *z * mask[f]
                            } else {
                                Complex32::new(0.0, 0.0)
                            }
                        })
                        .collect()
                })
                .collect();
            self.istft(&spec, len, lead)
        };
        let stem = |m| AudioBuffer {
            sample_rate: SAMPLE_RATE,
            left: render(m, 0),
            right: render(m, 1),
        };
        Ok(Stems {
            vocals: stem(&masks[0]),
            accompaniment: stem(&masks[1]),
        })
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
        let y = sep.istft(&sep.stft(&x, true), x.len(), true);
        let max_err = |a: &[f32], b: &[f32]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max)
        };
        assert!(max_err(&x, &y) < 1e-4);
        // Sin el marco inicial, el comienzo no se reconstruye (ventanas
        // incompletas), como en el grafo original de 2019.
        let y = sep.istft(&sep.stft(&x, false), x.len(), false);
        assert!(max_err(&x[N_FFT..], &y[N_FFT..]) < 1e-4);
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
            .separate(&buf, &mut |_| {
                calls += 1;
                true
            })
            .unwrap();
        assert!(calls >= 2);
        assert_eq!(stems.vocals.frames(), n);
        // Correlación de cada pista con su fuente.
        let corr = |a: &[f32], b: &[f32]| {
            let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
            dot / (a.iter().map(|x| x * x).sum::<f32>().sqrt()
                * b.iter().map(|x| x * x).sum::<f32>().sqrt())
        };
        let cv = corr(&stems.vocals.left, &voice);
        let ca = corr(&stems.accompaniment.left, &chords);
        assert!(cv > 0.8, "voz {cv}");
        assert!(ca > 0.8, "acompañamiento {ca}");
        assert!(rms(&stems.vocals.left) > 0.0 && rms(&stems.accompaniment.left) > 0.0);
        assert!(matches!(
            sep.separate(&buf, &mut |_| false),
            Err(AiError::Cancelled)
        ));
    }
}
