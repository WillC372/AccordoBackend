//! Cambios de tempo y de tono (procesamiento fuera de línea).
//!
//! Tres operaciones distintas, como exige la especificación:
//! - [`stretch`]: cambia el tempo y/o el tono de forma independiente
//!   (Signalsmith Stretch, MIT);
//! - [`varispeed`]: cambio de velocidad tipo cinta: tempo y tono a la vez.

use signalsmith_stretch::Stretch;

use crate::{AudioBuffer, AudioError, resample::resample};

/// Límites razonables de calidad.
pub const MIN_TEMPO: f64 = 0.25;
pub const MAX_TEMPO: f64 = 4.0;
pub const MAX_SEMITONES: f32 = 24.0;

/// Cambia el tempo (`tempo_ratio` > 1 = más rápido) y transpone `semitones`
/// conservando, respectivamente, la afinación y la duración.
pub fn stretch(
    input: &AudioBuffer,
    tempo_ratio: f64,
    semitones: f32,
) -> Result<AudioBuffer, AudioError> {
    if !(MIN_TEMPO..=MAX_TEMPO).contains(&tempo_ratio) || !tempo_ratio.is_finite() {
        return Err(AudioError::Resample(format!(
            "tempo ratio {tempo_ratio} out of range"
        )));
    }
    if !semitones.is_finite() || semitones.abs() > MAX_SEMITONES {
        return Err(AudioError::Resample(format!(
            "transposition {semitones} out of range"
        )));
    }
    let n = input.frames();
    let out_len = ((n as f64) / tempo_ratio).round().max(1.0) as usize;
    let mut interleaved = Vec::with_capacity(n * 2);
    for (l, r) in input.left.iter().zip(&input.right) {
        interleaved.push(*l);
        interleaved.push(*r);
    }
    let mut out = vec![0.0f32; out_len * 2];
    let mut s = Stretch::preset_default(2, input.sample_rate);
    s.set_transpose_factor_semitones(semitones, None);
    if !s.exact(&interleaved, &mut out) {
        return Err(AudioError::Resample("stretch failed".into()));
    }
    let (mut left, mut right) = (Vec::with_capacity(out_len), Vec::with_capacity(out_len));
    for frame in out.chunks_exact(2) {
        left.push(frame[0]);
        right.push(frame[1]);
    }
    Ok(AudioBuffer {
        sample_rate: input.sample_rate,
        left,
        right,
    })
}

/// Velocidad tipo cinta: `ratio` 2.0 = doble de rápido y una octava más agudo.
pub fn varispeed(input: &AudioBuffer, ratio: f64) -> Result<AudioBuffer, AudioError> {
    if !(MIN_TEMPO..=MAX_TEMPO).contains(&ratio) || !ratio.is_finite() {
        return Err(AudioError::Resample(format!(
            "speed ratio {ratio} out of range"
        )));
    }
    // Reinterpretar las muestras a otra frecuencia y volver a la original.
    let as_if = AudioBuffer {
        sample_rate: (input.sample_rate as f64 * ratio).round() as u32,
        left: input.left.clone(),
        right: input.right.clone(),
    };
    resample(&as_if, input.sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, seconds: f32, sr: u32) -> AudioBuffer {
        let n = (seconds * sr as f32) as usize;
        let left: Vec<f32> = (0..n)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / sr as f32).sin() * 0.5)
            .collect();
        AudioBuffer {
            sample_rate: sr,
            right: left.clone(),
            left,
        }
    }

    fn freq(b: &AudioBuffer) -> f32 {
        let n = b.frames();
        let seg = &b.left[n / 5..n * 4 / 5];
        let crossings = seg.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        crossings as f32 * b.sample_rate as f32 / seg.len() as f32
    }

    #[test]
    fn tempo_change_keeps_pitch() {
        let out = stretch(&sine(440.0, 2.0, 48_000), 1.25, 0.0).unwrap();
        assert_eq!(out.frames(), 76_800);
        assert!((freq(&out) - 440.0).abs() < 4.0, "{}", freq(&out));
        let slow = stretch(&sine(440.0, 2.0, 48_000), 0.8, 0.0).unwrap();
        assert_eq!(slow.frames(), 120_000);
        assert!((freq(&slow) - 440.0).abs() < 4.0, "{}", freq(&slow));
    }

    #[test]
    fn pitch_change_keeps_duration() {
        let out = stretch(&sine(440.0, 2.0, 48_000), 1.0, 12.0).unwrap();
        assert_eq!(out.frames(), 96_000);
        assert!((freq(&out) - 880.0).abs() < 8.0, "{}", freq(&out));
        let down = stretch(&sine(440.0, 2.0, 48_000), 1.0, -2.0).unwrap();
        assert!((freq(&down) - 392.0).abs() < 5.0, "{}", freq(&down));
    }

    #[test]
    fn varispeed_changes_both() {
        let out = varispeed(&sine(440.0, 2.0, 48_000), 2.0).unwrap();
        assert_eq!(out.frames(), 48_000);
        assert!((freq(&out) - 880.0).abs() < 4.0, "{}", freq(&out));
    }

    #[test]
    fn rejects_out_of_range() {
        let b = sine(440.0, 0.1, 48_000);
        assert!(stretch(&b, 10.0, 0.0).is_err());
        assert!(stretch(&b, 1.0, 48.0).is_err());
        assert!(stretch(&b, f64::NAN, 0.0).is_err());
        assert!(varispeed(&b, 0.0).is_err());
    }
}
