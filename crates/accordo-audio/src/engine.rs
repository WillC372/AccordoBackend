//! Salida de audio en tiempo real con cpal (WASAPI en Windows).
//!
//! Reglas del hilo de audio: no reserva memoria, no bloquea, no hace E/S.
//! El grafo de mezcla se intercambia de forma atómica ([`ArcSwap`]) y el
//! transporte se controla con atómicos.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use arc_swap::ArcSwap;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

use crate::{AudioError, MixGraph};

/// Bloque máximo que se mezcla de una vez (el callback se divide si el dispositivo pide más).
const MAX_BLOCK: usize = 4096;

#[derive(Debug, Default)]
struct Transport {
    playing: AtomicBool,
    position: AtomicU64,
}

/// Estado del transporte visible para la interfaz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransportState {
    pub playing: bool,
    pub position_frames: u64,
    pub length_frames: u64,
    pub sample_rate: u32,
}

/// Motor de reproducción. El `Stream` de cpal vive en un hilo propio porque
/// no es `Send` en todas las plataformas.
pub struct AudioEngine {
    graph: Arc<ArcSwap<MixGraph>>,
    transport: Arc<Transport>,
    /// Grafos retirados: se liberan aquí, nunca en el hilo de audio.
    retired: Mutex<Vec<Arc<MixGraph>>>,
    sample_rate: u32,
    device_name: String,
    shutdown: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioEngine {
    /// Abre el dispositivo de salida predeterminado.
    pub fn start() -> Result<Self, AudioError> {
        let graph = Arc::new(ArcSwap::from_pointee(MixGraph::default()));
        let transport = Arc::new(Transport::default());
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(u32, String), AudioError>>();
        let (shutdown_tx, shutdown_rx) = mpsc::channel::<()>();
        let g = graph.clone();
        let t = transport.clone();
        let thread = std::thread::Builder::new()
            .name("accordo-audio-output".into())
            .spawn(move || {
                let stream = match open_stream(g, t) {
                    Ok((stream, rate, name)) => {
                        let _ = ready_tx.send(Ok((rate, name)));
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
        let (sample_rate, device_name) = ready_rx
            .recv()
            .map_err(|_| AudioError::Device("audio thread ended".into()))??;
        graph.store(Arc::new(MixGraph {
            sample_rate,
            ..Default::default()
        }));
        Ok(Self {
            graph,
            transport,
            retired: Mutex::new(Vec::new()),
            sample_rate,
            device_name,
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// Sustituye el grafo de mezcla sin interrumpir la reproducción.
    pub fn set_graph(&self, graph: MixGraph) {
        let old = self.graph.swap(Arc::new(graph));
        if let Ok(mut retired) = self.retired.lock() {
            // El hilo de audio solo toma el grafo durante un callback (milisegundos);
            // para cuando llega el siguiente cambio, los anteriores ya no se usan.
            retired.clear();
            retired.push(old);
        }
    }

    pub fn play(&self) {
        let len = self.graph.load().length();
        if self.transport.position.load(Ordering::Acquire) >= len {
            self.transport.position.store(0, Ordering::Release);
        }
        self.transport.playing.store(true, Ordering::Release);
    }

    pub fn pause(&self) {
        self.transport.playing.store(false, Ordering::Release);
    }

    pub fn stop(&self) {
        self.pause();
        self.transport.position.store(0, Ordering::Release);
    }

    pub fn seek(&self, frame: u64) {
        self.transport.position.store(frame, Ordering::Release);
    }

    pub fn state(&self) -> TransportState {
        TransportState {
            playing: self.transport.playing.load(Ordering::Acquire),
            position_frames: self.transport.position.load(Ordering::Acquire),
            length_frames: self.graph.load().length(),
            sample_rate: self.sample_rate,
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn open_stream(
    graph: Arc<ArcSwap<MixGraph>>,
    transport: Arc<Transport>,
) -> Result<(cpal::Stream, u32, String), AudioError> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(AudioError::NoDevice)?;
    let name = device.name().unwrap_or_else(|_| "?".into());
    let supported = device
        .default_output_config()
        .map_err(|e| AudioError::Device(e.to_string()))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let rate = config.sample_rate.0;
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&device, &config, graph, transport),
        cpal::SampleFormat::I16 => build::<i16>(&device, &config, graph, transport),
        cpal::SampleFormat::U16 => build::<u16>(&device, &config, graph, transport),
        cpal::SampleFormat::I32 => build::<i32>(&device, &config, graph, transport),
        other => {
            return Err(AudioError::Device(format!(
                "unsupported sample format {other}"
            )));
        }
    }?;
    stream
        .play()
        .map_err(|e| AudioError::Device(e.to_string()))?;
    Ok((stream, rate, name))
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    graph: Arc<ArcSwap<MixGraph>>,
    transport: Arc<Transport>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let mut left = vec![0.0f32; MAX_BLOCK];
    let mut right = vec![0.0f32; MAX_BLOCK];
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                let frames = data.len() / channels;
                let g = graph.load();
                let mut done = 0;
                while done < frames {
                    let n = (frames - done).min(MAX_BLOCK);
                    let (l, r) = (&mut left[..n], &mut right[..n]);
                    if transport.playing.load(Ordering::Acquire) {
                        let pos = transport.position.load(Ordering::Acquire);
                        g.render(pos, l, r);
                        let end = g.length();
                        let next = pos + n as u64;
                        transport
                            .position
                            .store(next.min(end.max(pos)), Ordering::Release);
                        if next >= end {
                            transport.playing.store(false, Ordering::Release);
                        }
                    } else {
                        l.fill(0.0);
                        r.fill(0.0);
                    }
                    write_interleaved(
                        &mut data[done * channels..(done + n) * channels],
                        channels,
                        l,
                        r,
                    );
                    done += n;
                }
            },
            |err| eprintln!("audio stream error: {err}"),
            None,
        )
        .map_err(|e| AudioError::Device(e.to_string()))
}

/// Copia estéreo planar a la disposición del dispositivo, con limitación suave a ±1.
fn write_interleaved<T: SizedSample + FromSample<f32>>(
    out: &mut [T],
    channels: usize,
    l: &[f32],
    r: &[f32],
) {
    for (i, frame) in out.chunks_exact_mut(channels).enumerate() {
        let (a, b) = (l[i].clamp(-1.0, 1.0), r[i].clamp(-1.0, 1.0));
        match channels {
            1 => frame[0] = T::from_sample((a + b) * 0.5),
            _ => {
                frame[0] = T::from_sample(a);
                frame[1] = T::from_sample(b);
                for s in &mut frame[2..] {
                    *s = T::from_sample(0.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaving_layouts() {
        let l = [0.5, 2.0];
        let r = [-0.5, -2.0];
        let mut stereo = [0.0f32; 4];
        write_interleaved(&mut stereo, 2, &l, &r);
        assert_eq!(stereo, [0.5, -0.5, 1.0, -1.0], "recorta a ±1");
        let mut mono = [0.0f32; 2];
        write_interleaved(&mut mono, 1, &l, &r);
        assert_eq!(mono, [0.0, 0.0]);
        let mut quad = [9.0f32; 8];
        write_interleaved(&mut quad, 4, &l, &r);
        assert_eq!(quad, [0.5, -0.5, 0.0, 0.0, 1.0, -1.0, 0.0, 0.0]);
        let mut ints = [0i16; 2];
        write_interleaved(&mut ints, 2, &[1.0], &[-1.0]);
        assert_eq!(ints, [i16::MAX, i16::MIN]);
    }

    #[test]
    fn start_reports_missing_device_cleanly() {
        // En CI y contenedores no suele haber tarjeta de sonido: debe devolver un
        // error tipado, nunca entrar en pánico. Con dispositivo, debe arrancar.
        match AudioEngine::start() {
            Ok(engine) => {
                assert!(engine.sample_rate() > 0);
                assert!(!engine.state().playing);
            }
            Err(e) => assert!(
                matches!(e, AudioError::NoDevice | AudioError::Device(_)),
                "{e}"
            ),
        }
    }
}
