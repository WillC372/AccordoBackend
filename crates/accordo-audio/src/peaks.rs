//! Picos de forma de onda (mínimo/máximo por bloque) para dibujar el audio.
//!
//! Se calculan una vez por medio y se guardan en `cache/` del proyecto con un
//! formato binario pequeño y versionado.

use crate::{AudioBuffer, AudioError};

/// Muestras de audio por pico. A 48 kHz son ~187 picos por segundo,
/// suficiente para un zoom de hasta ~190 píxeles por segundo sin perder detalle.
pub const FRAMES_PER_PEAK: u32 = 256;

const MAGIC: &[u8; 4] = b"ACPK";
const VERSION: u8 = 1;

/// Picos cuantizados a `i8` (−127..127) de la mezcla de ambos canales.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peaks {
    pub sample_rate: u32,
    pub frames_per_peak: u32,
    pub min: Vec<i8>,
    pub max: Vec<i8>,
}

fn quantize(x: f32) -> i8 {
    (x.clamp(-1.0, 1.0) * 127.0).round() as i8
}

impl Peaks {
    pub fn compute(buffer: &AudioBuffer, frames_per_peak: u32) -> Self {
        let n = frames_per_peak.max(1) as usize;
        let count = buffer.frames().div_ceil(n);
        let mut min = Vec::with_capacity(count);
        let mut max = Vec::with_capacity(count);
        for (l, r) in buffer.left.chunks(n).zip(buffer.right.chunks(n)) {
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for (&a, &b) in l.iter().zip(r) {
                lo = lo.min(a).min(b);
                hi = hi.max(a).max(b);
            }
            min.push(quantize(lo));
            max.push(quantize(hi));
        }
        Self {
            sample_rate: buffer.sample_rate,
            frames_per_peak: n as u32,
            min,
            max,
        }
    }

    pub fn len(&self) -> usize {
        self.min.len()
    }

    pub fn is_empty(&self) -> bool {
        self.min.is_empty()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17 + self.len() * 2);
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&self.frames_per_peak.to_le_bytes());
        out.extend_from_slice(&(self.len() as u32).to_le_bytes());
        for (lo, hi) in self.min.iter().zip(&self.max) {
            out.push(*lo as u8);
            out.push(*hi as u8);
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, AudioError> {
        let bad = || AudioError::Unsupported("invalid peaks cache".into());
        if bytes.len() < 17 || &bytes[..4] != MAGIC || bytes[4] != VERSION {
            return Err(bad());
        }
        let u32_at = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().expect("4 bytes"));
        let (sample_rate, frames_per_peak, count) = (u32_at(5), u32_at(9), u32_at(13) as usize);
        let body = &bytes[17..];
        if body.len() != count * 2 || frames_per_peak == 0 || sample_rate == 0 {
            return Err(bad());
        }
        let (mut min, mut max) = (Vec::with_capacity(count), Vec::with_capacity(count));
        for pair in body.chunks_exact(2) {
            min.push(pair[0] as i8);
            max.push(pair[1] as i8);
        }
        Ok(Self {
            sample_rate,
            frames_per_peak,
            min,
            max,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_min_max_per_block() {
        let buf = AudioBuffer {
            sample_rate: 48_000,
            left: vec![0.0, 0.5, -0.25, 1.5, 0.1],
            right: vec![0.0, -1.0, 0.0, 0.0, 0.2],
        };
        let p = Peaks::compute(&buf, 2);
        assert_eq!(p.len(), 3);
        assert_eq!(p.min, vec![-127, -32, 13]);
        assert_eq!(p.max, vec![64, 127, 25], "se recorta a ±1");
    }

    #[test]
    fn bytes_roundtrip_and_rejects_corruption() {
        let buf = AudioBuffer {
            sample_rate: 44_100,
            left: (0..1000).map(|i| (i as f32 * 0.05).sin()).collect(),
            right: vec![0.0; 1000],
        };
        let p = Peaks::compute(&buf, FRAMES_PER_PEAK);
        let bytes = p.to_bytes();
        assert_eq!(Peaks::from_bytes(&bytes).unwrap(), p);
        assert!(Peaks::from_bytes(&bytes[..bytes.len() - 1]).is_err());
        assert!(Peaks::from_bytes(b"nope").is_err());
        let mut wrong_version = bytes.clone();
        wrong_version[4] = 99;
        assert!(Peaks::from_bytes(&wrong_version).is_err());
    }
}
