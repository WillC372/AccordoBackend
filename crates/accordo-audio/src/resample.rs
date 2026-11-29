//! Remuestreo de alta calidad (rubato, MIT) que conserva tono y duración.

use rubato::{FftFixedIn, Resampler};

use crate::{AudioBuffer, AudioError};

const CHUNK: usize = 1024;

/// Convierte el buffer a `target_rate`. Devuelve una copia si ya coincide.
pub fn resample(input: &AudioBuffer, target_rate: u32) -> Result<AudioBuffer, AudioError> {
    if input.sample_rate == target_rate {
        return Ok(input.clone());
    }
    let n = input.frames();
    let expected = (n as u64 * target_rate as u64).div_ceil(input.sample_rate as u64) as usize;
    let mut r = FftFixedIn::<f32>::new(
        input.sample_rate as usize,
        target_rate as usize,
        CHUNK,
        2,
        2,
    )
    .map_err(|e| AudioError::Resample(e.to_string()))?;
    let delay = r.output_delay();
    let mut left = Vec::with_capacity(expected + delay + CHUNK * 2);
    let mut right = Vec::with_capacity(expected + delay + CHUNK * 2);
    fn append(l: &mut Vec<f32>, r: &mut Vec<f32>, o: Vec<Vec<f32>>) {
        l.extend_from_slice(&o[0]);
        r.extend_from_slice(&o[1]);
    }

    let mut pos = 0;
    while pos + r.input_frames_next() <= n {
        let need = r.input_frames_next();
        let chunk = [&input.left[pos..pos + need], &input.right[pos..pos + need]];
        append(
            &mut left,
            &mut right,
            r.process(&chunk, None)
                .map_err(|e| AudioError::Resample(e.to_string()))?,
        );
        pos += need;
    }
    if pos < n {
        let rest = [&input.left[pos..], &input.right[pos..]];
        append(
            &mut left,
            &mut right,
            r.process_partial(Some(&rest), None)
                .map_err(|e| AudioError::Resample(e.to_string()))?,
        );
    }
    // Vaciar el retardo interno del filtro.
    while left.len() < expected + delay {
        let before = left.len();
        append(
            &mut left,
            &mut right,
            r.process_partial::<&[f32]>(None, None)
                .map_err(|e| AudioError::Resample(e.to_string()))?,
        );
        if left.len() == before {
            break;
        }
    }
    let take = |v: Vec<f32>| -> Vec<f32> {
        let mut v: Vec<f32> = v.into_iter().skip(delay).take(expected).collect();
        v.resize(expected, 0.0);
        v
    };
    Ok(AudioBuffer {
        sample_rate: target_rate,
        left: take(left),
        right: take(right),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{decode_file, estimate_freq, write_sine};

    #[test]
    fn preserves_duration_and_pitch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.wav");
        write_sine(&path, 44_100, 2, 440.0, 2.0);
        let buf = decode_file(&path).unwrap();
        let out = resample(&buf, 48_000).unwrap();
        assert_eq!(out.sample_rate, 48_000);
        assert_eq!(out.frames(), 96_000);
        let f = estimate_freq(&out.left[4_800..91_200], 48_000);
        assert!((f - 440.0).abs() < 2.0, "freq {f}");
        // La señal no debe estar desplazada: el inicio sigue cerca de cero y sube.
        assert!(out.left[0].abs() < 0.05);
        assert!((out.peak() - 0.5).abs() < 0.02, "peak {}", out.peak());
    }

    #[test]
    fn downsampling_and_identity() {
        let buf = AudioBuffer {
            sample_rate: 96_000,
            left: (0..9_600).map(|i| (i as f32 * 0.01).sin()).collect(),
            right: vec![0.0; 9_600],
        };
        let out = resample(&buf, 48_000).unwrap();
        assert_eq!(out.frames(), 4_800);
        assert_eq!(resample(&out, 48_000).unwrap(), out);
    }
}
