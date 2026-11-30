//! Reproducción de partes con un banco SoundFont (SF2) usando rustysynth
//! (MIT). Cada parte se renderiza fuera de línea a un búfer, que el mezclador
//! reproduce como un clip; así el hilo de audio no sintetiza nada.
//!
//! Los cambios de nota se aplican al inicio del siguiente bloque interno de
//! rustysynth (64 muestras, ≈1,3 ms a 48 kHz).

use std::path::Path;
use std::sync::Arc;

use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};

use crate::{AudioBuffer, AudioError};

/// Nota MIDI con tiempos en muestras.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MidiNote {
    pub start: u64,
    pub length: u64,
    pub key: u8,
    pub velocity: u8,
}

/// Cola tras la última nota para que se apaguen las colas de las muestras.
const RELEASE_SECONDS: f64 = 2.0;
const MASTER_VOLUME: f32 = 1.5;
/// Canal MIDI de percusión General MIDI (10, base 0 = 9).
const DRUM_CHANNEL: i32 = 9;

pub struct SoundFontBank {
    sound_font: Arc<SoundFont>,
}

impl SoundFontBank {
    pub fn load(path: &Path) -> Result<Self, AudioError> {
        let mut file = std::io::BufReader::new(std::fs::File::open(path)?);
        let sound_font = SoundFont::new(&mut file)
            .map_err(|e| AudioError::Unsupported(format!("soundfont: {e:?}")))?;
        Ok(Self {
            sound_font: Arc::new(sound_font),
        })
    }

    /// Renderiza `notes` con el programa General MIDI `program` (o el kit de
    /// percusión si `percussion`). El búfer empieza en la muestra 0 de la línea
    /// de tiempo y termina cuando se apaga la última nota.
    pub fn render(
        &self,
        notes: &[MidiNote],
        program: u8,
        percussion: bool,
        sample_rate: u32,
    ) -> Result<AudioBuffer, AudioError> {
        let settings = SynthesizerSettings::new(sample_rate as i32);
        let mut synth = Synthesizer::new(&self.sound_font, &settings)
            .map_err(|e| AudioError::Device(format!("synthesizer: {e:?}")))?;
        // Volumen maestro de rustysynth (0,5 por defecto): se sube para que
        // las partes queden a un nivel parecido al del audio importado.
        synth.set_master_volume(MASTER_VOLUME);
        let channel = if percussion { DRUM_CHANNEL } else { 0 };
        // En el canal de percusión el programa elige el kit (0 estándar, 25 electrónico…).
        synth.process_midi_message(channel, 0xC0, program.min(127) as i32, 0);
        // Eventos (instante, es_inicio, tecla, velocidad); los finales van antes
        // que los inicios en el mismo instante para repetir notas iguales.
        let mut events: Vec<(u64, bool, u8, u8)> = Vec::with_capacity(notes.len() * 2);
        for n in notes {
            events.push((n.start, true, n.key, n.velocity.clamp(1, 127)));
            events.push((n.start + n.length.max(1), false, n.key, 0));
        }
        events.sort_by_key(|e| (e.0, e.1));
        let end = events.last().map_or(0, |e| e.0) + (RELEASE_SECONDS * sample_rate as f64) as u64;
        let mut left = vec![0.0f32; end as usize];
        let mut right = vec![0.0f32; end as usize];
        let mut pos = 0usize;
        for (at, on, key, vel) in events {
            let at = at as usize;
            if at > pos {
                synth.render(&mut left[pos..at], &mut right[pos..at]);
                pos = at;
            }
            if on {
                synth.note_on(channel, key as i32, vel as i32);
            } else {
                synth.note_off(channel, key as i32);
            }
        }
        if pos < left.len() {
            let (l, r) = (&mut left[pos..], &mut right[pos..]);
            synth.render(l, r);
        }
        // Recortar el silencio final.
        let last = left
            .iter()
            .zip(&right)
            .rposition(|(l, r)| l.abs() > 1e-5 || r.abs() > 1e-5)
            .map_or(0, |i| i + 1);
        left.truncate(last);
        right.truncate(last);
        Ok(AudioBuffer {
            sample_rate,
            left,
            right,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank() -> SoundFontBank {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/soundfonts/GeneralUser-GS.sf2");
        SoundFontBank::load(&path).unwrap()
    }

    /// Frecuencia fundamental por autocorrelación (100–1000 Hz).
    fn freq(x: &[f32], sr: u32) -> f32 {
        let (lo, hi) = ((sr / 1000) as usize, (sr / 100) as usize);
        let n = x.len() - hi;
        let ac = |lag: usize| (0..n).map(|i| x[i] * x[i + lag]).sum::<f32>();
        let best = (lo..=hi).max_by(|&a, &b| ac(a).total_cmp(&ac(b))).unwrap();
        sr as f32 / best as f32
    }

    #[test]
    fn renders_pitched_programs_at_the_right_time() {
        let b = bank();
        let sr = 48_000;
        // La4 de flauta (programa 73) desde 0,5 s durante 1 s.
        let notes = [MidiNote {
            start: 24_000,
            length: 48_000,
            key: 69,
            velocity: 100,
        }];
        let out = b.render(&notes, 73, false, sr).unwrap();
        let first = out.left.iter().position(|s| s.abs() > 1e-3).unwrap();
        assert!((23_900..24_600).contains(&first), "{first}");
        let f = freq(&out.left[36_000..44_000], sr);
        assert!((f - 440.0).abs() < 6.0, "{f}");
        assert!(out.peak() > 0.02);
        // Un piano (programa 0) en la misma nota suena distinto (otro timbre).
        let piano = b.render(&notes, 0, false, sr).unwrap();
        let d: f32 = piano.left[30_000..40_000]
            .iter()
            .zip(&out.left[30_000..40_000])
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(d > 1.0);
    }

    #[test]
    fn percussion_uses_the_drum_kit_and_silence_is_empty() {
        let b = bank();
        let kick = [MidiNote {
            start: 0,
            length: 4_800,
            key: 36,
            velocity: 110,
        }];
        let out = b.render(&kick, 0, true, 48_000).unwrap();
        assert!(out.peak() > 0.05);
        assert!(out.frames() < 48_000 * 3);
        // El kit electrónico (programa 25) suena distinto del estándar.
        let electronic = b.render(&kick, 25, true, 48_000).unwrap();
        assert!(electronic.peak() > 0.05);
        let n = out.frames().min(electronic.frames()).min(9_600);
        let diff: f32 = (0..n)
            .map(|i| (out.left[i] - electronic.left[i]).abs())
            .sum();
        assert!(diff > 1.0, "{diff}");
        let empty = b.render(&[], 0, false, 48_000).unwrap();
        assert_eq!(empty.frames(), 0);
    }
}
