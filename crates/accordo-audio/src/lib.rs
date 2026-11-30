//! Motor de audio de ACCORDO.
//!
//! - [`decode`]: lee WAV, FLAC, MP3, OGG/Vorbis y AIFF a estéreo `f32`.
//! - [`resample`]: cambia la frecuencia de muestreo conservando tono y duración.
//! - [`mixer`]: mezcla pistas y clips por bloques, sin reservar memoria.
//! - [`engine`]: salida en tiempo real con cpal; el hilo de audio nunca se bloquea.

pub mod buffer;
pub mod decode;
pub mod engine;
pub mod mixer;
pub mod peaks;
pub mod recorder;
pub mod resample;
pub mod soundfont;
pub mod stretch;
pub mod synth;

pub use buffer::AudioBuffer;
pub use decode::{AudioInfo, decode_file, probe_file};
pub use engine::{AudioEngine, TransportState};
pub use mixer::{MixClip, MixGraph, MixTrack, db_to_gain};
pub use peaks::{FRAMES_PER_PEAK, Peaks};
pub use recorder::{Recorder, RecorderStatus};
pub use soundfont::{MidiNote, SoundFontBank};
pub use synth::{SynthNote, Timbre, midi_to_freq};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("unsupported or corrupt audio file: {0}")]
    Unsupported(String),
    #[error("audio file is too long ({seconds:.0} s); the limit is {limit} s")]
    TooLong { seconds: f64, limit: u64 },
    #[error("resampling failed: {0}")]
    Resample(String),
    #[error("no audio output device available")]
    NoDevice,
    #[error("audio device error: {0}")]
    Device(String),
}

impl AudioError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "audio.io",
            Self::Unsupported(_) => "audio.unsupported",
            Self::TooLong { .. } => "audio.too_long",
            Self::Resample(_) => "audio.resample",
            Self::NoDevice => "audio.no_device",
            Self::Device(_) => "audio.device",
        }
    }
}
