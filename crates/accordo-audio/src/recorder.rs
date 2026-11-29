//! Grabación desde el dispositivo de entrada predeterminado (micrófono o
//! interfaz de audio). Como en la salida, el `Stream` de cpal vive en un hilo
//! propio. Las muestras se acumulan en memoria (≈21 MB por minuto estéreo a
//! 44,1 kHz) y se escriben al proyecto al detener.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

use crate::{AudioBuffer, AudioError};

/// Duración máxima de una toma.
pub const MAX_SECONDS: u64 = 60 * 60;

#[derive(Default)]
struct Shared {
    /// Muestras intercaladas tal como llegan del dispositivo.
    samples: Mutex<Vec<f32>>,
    /// Pico desde la última lectura (bits de un f32).
    peak: AtomicU32,
    frames: AtomicU64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecorderStatus {
    pub seconds: f64,
    /// Pico (0..1) desde la consulta anterior.
    pub peak: f32,
}

pub struct Recorder {
    shared: Arc<Shared>,
    sample_rate: u32,
    channels: u16,
    device_name: String,
    shutdown: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Recorder {
    /// Abre la entrada predeterminada y empieza a grabar.
    pub fn start() -> Result<Self, AudioError> {
        let shared = Arc::new(Shared::default());
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(u32, u16, String), AudioError>>();
        let (shutdown_tx, shutdown_rx) = mpsc::channel::<()>();
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("accordo-audio-input".into())
            .spawn(move || {
                let stream = match open_input(s) {
                    Ok((stream, rate, channels, name)) => {
                        let _ = ready_tx.send(Ok((rate, channels, name)));
                        stream
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = shutdown_rx.recv();
                drop(stream);
            })?;
        let (sample_rate, channels, device_name) = ready_rx
            .recv()
            .map_err(|_| AudioError::Device("input thread ended".into()))??;
        Ok(Self {
            shared,
            sample_rate,
            channels,
            device_name,
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
        })
    }

    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    pub fn status(&self) -> RecorderStatus {
        let bits = self.shared.peak.swap(0, Ordering::AcqRel);
        RecorderStatus {
            seconds: self.shared.frames.load(Ordering::Acquire) as f64 / self.sample_rate as f64,
            peak: f32::from_bits(bits),
        }
    }

    /// Detiene la grabación y devuelve el audio (mono se duplica en estéreo).
    pub fn finish(mut self) -> AudioBuffer {
        self.close();
        let samples = std::mem::take(
            &mut *self
                .shared
                .samples
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        deinterleave(&samples, self.channels as usize, self.sample_rate)
    }

    fn close(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close();
    }
}

/// Convierte muestras intercaladas de `channels` canales en un búfer estéreo:
/// mono se duplica; con más de dos canales se toman los dos primeros.
pub fn deinterleave(samples: &[f32], channels: usize, sample_rate: u32) -> AudioBuffer {
    let channels = channels.max(1);
    let frames = samples.len() / channels;
    let (mut left, mut right) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    for f in samples.chunks_exact(channels) {
        left.push(f[0]);
        right.push(if channels > 1 { f[1] } else { f[0] });
    }
    AudioBuffer {
        sample_rate,
        left,
        right,
    }
}

/// Añade un bloque al acumulado y actualiza nivel y duración.
fn push_block(shared: &Shared, block: &[f32], channels: usize, max_frames: u64) {
    let frames = (block.len() / channels) as u64;
    if shared.frames.load(Ordering::Relaxed) + frames > max_frames {
        return;
    }
    let peak = block.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let mut old = shared.peak.load(Ordering::Acquire);
    while peak > f32::from_bits(old) {
        match shared.peak.compare_exchange_weak(
            old,
            peak.to_bits(),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(current) => old = current,
        }
    }
    if let Ok(mut s) = shared.samples.lock() {
        s.extend_from_slice(block);
    }
    shared.frames.fetch_add(frames, Ordering::AcqRel);
}

fn open_input(shared: Arc<Shared>) -> Result<(cpal::Stream, u32, u16, String), AudioError> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or(AudioError::NoDevice)?;
    let name = device.name().unwrap_or_else(|_| "?".into());
    let supported = device
        .default_input_config()
        .map_err(|e| AudioError::Device(e.to_string()))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let (rate, channels) = (config.sample_rate.0, config.channels);
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&device, &config, shared),
        cpal::SampleFormat::I16 => build::<i16>(&device, &config, shared),
        cpal::SampleFormat::U16 => build::<u16>(&device, &config, shared),
        cpal::SampleFormat::I32 => build::<i32>(&device, &config, shared),
        other => {
            return Err(AudioError::Device(format!(
                "unsupported sample format {other}"
            )));
        }
    }?;
    stream
        .play()
        .map_err(|e| AudioError::Device(e.to_string()))?;
    Ok((stream, rate, channels, name))
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let max_frames = MAX_SECONDS * config.sample_rate.0 as u64;
    let mut block: Vec<f32> = Vec::new();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                block.clear();
                block.extend(data.iter().map(|s| s.to_sample::<f32>()));
                push_block(&shared, &block, channels, max_frames);
            },
            |e| eprintln!("audio input error: {e}"),
            None,
        )
        .map_err(|e| AudioError::Device(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deinterleave_mono_stereo_and_more() {
        let mono = deinterleave(&[0.1, 0.2, 0.3], 1, 48_000);
        assert_eq!(mono.left, [0.1, 0.2, 0.3]);
        assert_eq!(mono.right, mono.left);
        let stereo = deinterleave(&[0.1, -0.1, 0.2, -0.2], 2, 44_100);
        assert_eq!(
            (stereo.left.as_slice(), stereo.right.as_slice()),
            (&[0.1, 0.2][..], &[-0.1, -0.2][..])
        );
        let four = deinterleave(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0], 4, 48_000);
        assert_eq!((four.left, four.right), (vec![1.0, 5.0], vec![2.0, 6.0]));
    }

    #[test]
    fn blocks_accumulate_with_peak_and_limit() {
        let s = Shared::default();
        push_block(&s, &[0.1, -0.5, 0.2, 0.3], 2, 10);
        push_block(&s, &[0.05, 0.0], 2, 10);
        assert_eq!(s.frames.load(Ordering::Acquire), 3);
        assert_eq!(f32::from_bits(s.peak.load(Ordering::Acquire)), 0.5);
        assert_eq!(s.samples.lock().unwrap().len(), 6);
        // Por encima del límite se deja de acumular.
        push_block(&s, &[0.9; 20], 2, 10);
        assert_eq!(s.frames.load(Ordering::Acquire), 3);
    }
}
