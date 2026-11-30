//! Decodificación de archivos de audio con Symphonia (Rust puro, MPL-2.0).

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::{AudioBuffer, AudioError};

/// Duración máxima aceptada (protege la memoria ante archivos maliciosos o enormes).
pub const MAX_SECONDS: u64 = 3 * 60 * 60;

/// Metadatos básicos de un archivo de audio.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    /// Número de muestras por canal (puede ser `None` en formatos sin cabecera de duración).
    pub frames: Option<u64>,
    pub codec: String,
}

fn open(path: &Path) -> Result<Box<dyn FormatReader>, AudioError> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| AudioError::Unsupported(e.to_string()))?;
    Ok(probed.format)
}

/// Pista de audio que se sabe decodificar (en un video, la pista de imagen
/// se ignora aunque vaya primero).
fn is_audio(t: &symphonia::core::formats::Track) -> bool {
    t.codec_params.codec != CODEC_TYPE_NULL
        && t.codec_params.sample_rate.is_some()
        && symphonia::default::get_codecs()
            .get_codec(t.codec_params.codec)
            .is_some()
}

/// Lee los metadatos sin decodificar todo el archivo.
pub fn probe_file(path: impl AsRef<Path>) -> Result<AudioInfo, AudioError> {
    let format = open(path.as_ref())?;
    let track = format
        .tracks()
        .iter()
        .find(|t| is_audio(t))
        .ok_or_else(|| AudioError::Unsupported("no audio track".into()))?;
    let p = &track.codec_params;
    let codec = symphonia::default::get_codecs()
        .get_codec(p.codec)
        .map(|d| d.short_name.to_owned())
        .unwrap_or_else(|| "unknown".into());
    Ok(AudioInfo {
        sample_rate: p
            .sample_rate
            .ok_or_else(|| AudioError::Unsupported("unknown sample rate".into()))?,
        channels: p.channels.map_or(0, |c| c.count() as u16),
        frames: p.n_frames,
        codec,
    })
}

/// Decodifica el archivo completo a estéreo `f32` en su frecuencia original.
///
/// Mono se duplica en ambos canales. Más de dos canales se reducen a estéreo
/// (orden WAV/SMPTE: L, R, C, LFE, Ls, Rs; el LFE se descarta).
/// Los paquetes dañados se omiten (silencio) en lugar de abortar.
pub fn decode_file(path: impl AsRef<Path>) -> Result<AudioBuffer, AudioError> {
    let mut format = open(path.as_ref())?;
    let track = format
        .tracks()
        .iter()
        .find(|t| is_audio(t))
        .ok_or_else(|| AudioError::Unsupported("no audio track".into()))?;
    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or_else(|| AudioError::Unsupported("unknown sample rate".into()))?;
    if let Some(n) = track.codec_params.n_frames {
        let seconds = n as f64 / sample_rate as f64;
        if seconds > MAX_SECONDS as f64 {
            return Err(AudioError::TooLong {
                seconds,
                limit: MAX_SECONDS,
            });
        }
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| AudioError::Unsupported(e.to_string()))?;

    let mut max_frames = MAX_SECONDS as usize * sample_rate as usize;
    let mut out = AudioBuffer {
        sample_rate,
        left: Vec::new(),
        right: Vec::new(),
    };
    let mut rate_checked = false;
    let mut scratch: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(AudioError::Unsupported(e.to_string())),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(AudioError::Unsupported(e.to_string())),
        };
        let spec = *decoded.spec();
        // La frecuencia real es la que entrega el decodificador: en HE-AAC el
        // contenedor declara la de la reconstrucción SBR (p. ej. 44,1 kHz),
        // pero se decodifica la parte básica a la mitad (22,05 kHz). Usar la
        // del contenedor daría audio al doble de velocidad y una octava arriba.
        if !rate_checked {
            rate_checked = true;
            if spec.rate > 0 && spec.rate != out.sample_rate {
                out.sample_rate = spec.rate;
                max_frames = MAX_SECONDS as usize * spec.rate as usize;
            }
        }
        let channels = spec.channels.count();
        if channels == 0 {
            continue;
        }
        let needed = decoded.capacity() as u64;
        let sb = match &mut scratch {
            Some(sb) if sb.capacity() as u64 >= needed * channels as u64 => sb,
            _ => scratch.insert(SampleBuffer::<f32>::new(needed, spec)),
        };
        sb.copy_interleaved_ref(decoded);
        for frame in sb.samples().chunks_exact(channels) {
            let (l, r) = downmix(frame);
            out.left.push(l);
            out.right.push(r);
        }
        if out.left.len() > max_frames {
            return Err(AudioError::TooLong {
                seconds: out.left.len() as f64 / out.sample_rate as f64,
                limit: MAX_SECONDS,
            });
        }
    }
    if out.left.is_empty() {
        return Err(AudioError::Unsupported("no decodable audio".into()));
    }
    Ok(out)
}

fn downmix(frame: &[f32]) -> (f32, f32) {
    const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match frame.len() {
        1 => (frame[0], frame[0]),
        2 => (frame[0], frame[1]),
        n => {
            let mut l = frame[0];
            let mut r = frame[1];
            let c = frame[2] * K;
            l += c;
            r += c;
            if n >= 6 {
                l += frame[4] * K;
                r += frame[5] * K;
            }
            (l, r)
        }
    }
}

#[cfg(test)]
pub(crate) use tests::{estimate_freq, write_sine};

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn write_sine(path: &Path, sr: u32, channels: u16, freq: f32, seconds: f32) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: sr,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        let n = (sr as f32 * seconds) as u32;
        for i in 0..n {
            let s = (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin() * 0.5;
            for _ in 0..channels {
                w.write_sample((s * i16::MAX as f32) as i16).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    /// Frecuencia estimada por cruces por cero ascendentes.
    pub(crate) fn estimate_freq(samples: &[f32], sr: u32) -> f32 {
        let crossings = samples
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        crossings as f32 * sr as f32 / samples.len() as f32
    }

    #[test]
    fn decodes_mono_wav_to_stereo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("la440.wav");
        write_sine(&path, 44_100, 1, 440.0, 1.0);
        let info = probe_file(&path).unwrap();
        assert_eq!(info.sample_rate, 44_100);
        assert_eq!(info.channels, 1);
        assert_eq!(info.frames, Some(44_100));
        let buf = decode_file(&path).unwrap();
        assert_eq!(buf.frames(), 44_100);
        assert_eq!(buf.left, buf.right);
        assert!((buf.peak() - 0.5).abs() < 0.01);
        let f = estimate_freq(&buf.left, 44_100);
        assert!((f - 440.0).abs() < 2.0, "freq {f}");
    }

    /// AAC en M4A y la pista de audio de un video MP4 (imagen H.264 primero).
    /// Archivos de prueba generados con ffmpeg: un La 440 Hz de 1 s.
    #[test]
    fn decodes_aac_in_m4a_and_mp4_video() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for (name, sr) in [("la440.m4a", 44_100), ("video-la440.mp4", 48_000)] {
            let path = fixtures.join(name);
            let info = probe_file(&path).unwrap();
            assert_eq!(info.sample_rate, sr, "{name}");
            assert_eq!(info.codec, "aac", "{name}");
            let buf = decode_file(&path).unwrap();
            let secs = buf.duration_seconds();
            assert!((0.95..1.1).contains(&secs), "{name}: {secs}");
            let mid = &buf.left[buf.left.len() / 4..buf.left.len() * 3 / 4];
            let f = estimate_freq(mid, sr);
            assert!((f - 440.0).abs() < 3.0, "{name}: {f}");
        }
    }

    #[test]
    fn rejects_garbage_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("falso.mp3");
        std::fs::write(&path, b"esto no es audio en absoluto, solo texto").unwrap();
        assert!(matches!(
            decode_file(&path),
            Err(AudioError::Unsupported(_))
        ));
        assert!(matches!(
            decode_file(dir.path().join("no-existe.wav")),
            Err(AudioError::Io(_))
        ));
    }

    #[test]
    fn downmix_surround() {
        let (l, r) = downmix(&[1.0, 0.0, 0.0, 9.0, 0.0, 0.0]);
        assert_eq!((l, r), (1.0, 0.0), "el LFE se descarta");
        let (l, r) = downmix(&[0.0, 0.0, 1.0]);
        assert!((l - r).abs() < 1e-6 && (l - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
    }
}

#[cfg(test)]
mod he_aac_check {
    /// Comprobación manual con un archivo HE-AAC real (no se incluye en el
    /// repositorio): `HE_AAC=archivo.m4a cargo test -p accordo-audio he_aac -- --ignored`.
    #[test]
    #[ignore]
    fn he_aac_keeps_its_real_duration() {
        let path = std::env::var("HE_AAC").unwrap();
        let info = super::probe_file(&path).unwrap();
        let buf = super::decode_file(&path).unwrap();
        let container = info.frames.unwrap() as f64 / info.sample_rate as f64;
        println!(
            "contenedor {container:.1} s; decodificado {:.1} s a {} Hz",
            buf.duration_seconds(),
            buf.sample_rate
        );
        assert!((buf.duration_seconds() - container).abs() < 0.5);
    }
}
