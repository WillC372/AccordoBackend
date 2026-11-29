//! Mezcla por bloques. `render` no reserva memoria ni bloquea: apto para el
//! hilo de audio en tiempo real.

use std::sync::Arc;

use crate::AudioBuffer;
use crate::synth::{self, SynthNote, Timbre};

/// Clip ya preparado a la frecuencia del motor.
#[derive(Clone, Debug)]
pub struct MixClip {
    pub buffer: Arc<AudioBuffer>,
    /// Inicio en la línea de tiempo (muestras del motor).
    pub start: u64,
    /// Desplazamiento dentro del buffer de origen.
    pub offset: u64,
    pub length: u64,
    /// Ganancia lineal.
    pub gain: f32,
}

#[derive(Clone, Debug)]
pub struct MixTrack {
    pub clips: Vec<MixClip>,
    /// Notas a sintetizar (ordenadas por inicio) y su timbre.
    pub notes: Vec<SynthNote>,
    pub timbre: Timbre,
    /// Ganancia lineal (ver [`db_to_gain`]).
    pub gain: f32,
    /// -1 izquierda … 1 derecha.
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
}

/// Grafo de mezcla inmutable: se reconstruye fuera del hilo de audio y se
/// intercambia de forma atómica.
#[derive(Clone, Debug, Default)]
pub struct MixGraph {
    pub sample_rate: u32,
    pub tracks: Vec<MixTrack>,
}

/// Convierte decibelios a ganancia lineal; -96 dB o menos es silencio.
pub fn db_to_gain(db: f32) -> f32 {
    if db <= -96.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// Panorama de potencia constante (-3 dB en el centro).
fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos(), angle.sin())
}

impl MixGraph {
    /// Última muestra con contenido.
    pub fn length(&self) -> u64 {
        let clips = self
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| c.start + c.length);
        let notes = self.tracks.iter().flat_map(|t| {
            t.notes
                .iter()
                .map(move |n| n.start + synth::note_span(n, t.timbre, self.sample_rate))
        });
        clips.chain(notes).max().unwrap_or(0)
    }

    /// Escribe `left.len()` muestras a partir de `position` (sobrescribe la salida).
    pub fn render(&self, position: u64, left: &mut [f32], right: &mut [f32]) {
        debug_assert_eq!(left.len(), right.len());
        left.fill(0.0);
        right.fill(0.0);
        let n = left.len() as u64;
        let any_solo = self.tracks.iter().any(|t| t.solo);
        for track in &self.tracks {
            if track.mute || (any_solo && !track.solo) || track.gain == 0.0 {
                continue;
            }
            let (pl, pr) = pan_gains(track.pan);
            for clip in &track.clips {
                let clip_end = clip.start + clip.length;
                let from = position.max(clip.start);
                let to = (position + n).min(clip_end);
                if from >= to {
                    continue;
                }
                let src_start = (clip.offset + (from - clip.start)) as usize;
                let available = clip.buffer.frames().saturating_sub(src_start);
                let count = ((to - from) as usize).min(available);
                let dst = (from - position) as usize;
                let gl = clip.gain * track.gain * pl;
                let gr = clip.gain * track.gain * pr;
                let src_l = &clip.buffer.left[src_start..src_start + count];
                let src_r = &clip.buffer.right[src_start..src_start + count];
                for i in 0..count {
                    left[dst + i] += src_l[i] * gl;
                    right[dst + i] += src_r[i] * gr;
                }
            }
            if !track.notes.is_empty() {
                let (gl, gr) = (track.gain * pl, track.gain * pr);
                let block_end = position + n;
                let upto = track.notes.partition_point(|x| x.start < block_end);
                for note in &track.notes[..upto] {
                    if note.start + synth::note_span(note, track.timbre, self.sample_rate)
                        <= position
                    {
                        continue;
                    }
                    synth::render_with(
                        note,
                        track.timbre,
                        self.sample_rate,
                        position,
                        left.len(),
                        |i, v| {
                            left[i] += v * gl;
                            right[i] += v * gr;
                        },
                    );
                }
            }
        }
    }

    /// Render completo fuera de línea (exportación y pruebas).
    pub fn render_all(&self) -> AudioBuffer {
        let len = self.length() as usize;
        let mut out = AudioBuffer::silent(self.sample_rate, len);
        const BLOCK: usize = 512;
        let mut pos = 0;
        while pos < len {
            let end = (pos + BLOCK).min(len);
            let (l, r) = (&mut out.left[pos..end], &mut out.right[pos..end]);
            self.render(pos as u64, l, r);
            pos = end;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ones(n: usize) -> Arc<AudioBuffer> {
        Arc::new(AudioBuffer {
            sample_rate: 48_000,
            left: vec![1.0; n],
            right: vec![1.0; n],
        })
    }

    fn track(clips: Vec<MixClip>) -> MixTrack {
        MixTrack {
            clips,
            notes: Vec::new(),
            timbre: Timbre::Wind,
            gain: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
        }
    }

    fn clip(buffer: Arc<AudioBuffer>, start: u64, offset: u64, length: u64) -> MixClip {
        MixClip {
            buffer,
            start,
            offset,
            length,
            gain: 1.0,
        }
    }

    #[test]
    fn clip_placement_is_sample_accurate() {
        let g = MixGraph {
            sample_rate: 48_000,
            tracks: vec![track(vec![clip(ones(100), 10, 0, 100)])],
        };
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        g.render(0, &mut l, &mut r);
        assert!(l[..10].iter().all(|&s| s == 0.0));
        assert!(l[10..].iter().all(|&s| s > 0.0));
        g.render(64, &mut l, &mut r);
        // 110 - 64 = 46 muestras con señal, el resto silencio.
        assert!(l[..46].iter().all(|&s| s > 0.0));
        assert!(l[46..].iter().all(|&s| s == 0.0));
        assert_eq!(g.length(), 110);
    }

    #[test]
    fn offset_and_short_source_are_safe() {
        let src = Arc::new(AudioBuffer {
            sample_rate: 48_000,
            left: (0..10).map(|i| i as f32).collect(),
            right: vec![0.0; 10],
        });
        // Longitud mayor que el material disponible: no debe leer fuera de rango.
        let g = MixGraph {
            sample_rate: 48_000,
            tracks: vec![MixTrack {
                pan: -1.0,
                ..track(vec![clip(src, 0, 5, 50)])
            }],
        };
        let out = g.render_all();
        assert_eq!(out.frames(), 50);
        assert_eq!(&out.left[..5], &[5.0, 6.0, 7.0, 8.0, 9.0]);
        assert!(out.left[5..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn synth_notes_are_mixed_and_extend_length() {
        let g = MixGraph {
            sample_rate: 48_000,
            tracks: vec![MixTrack {
                notes: vec![SynthNote {
                    start: 4_800,
                    length: 48_000,
                    freq: 440.0,
                    velocity: 1.0,
                }],
                timbre: Timbre::Wind,
                pan: -1.0,
                ..track(vec![])
            }],
        };
        assert!(g.length() > 52_800, "incluye el release");
        let out = g.render_all();
        assert!(out.left[..4_800].iter().all(|&s| s == 0.0));
        assert!(out.left[10_000..50_000].iter().any(|&s| s.abs() > 0.1));
        assert!(
            out.right.iter().all(|&s| s.abs() < 1e-6),
            "panorama a la izquierda"
        );
    }

    #[test]
    fn mute_solo_gain_pan() {
        let base = |gain: f32, pan: f32, mute: bool, solo: bool| MixTrack {
            gain,
            pan,
            mute,
            solo,
            ..track(vec![clip(ones(4), 0, 0, 4)])
        };
        let render = |tracks: Vec<MixTrack>| {
            MixGraph {
                sample_rate: 48_000,
                tracks,
            }
            .render_all()
        };
        // Centro: -3 dB en cada canal.
        let c = render(vec![base(1.0, 0.0, false, false)]);
        let k = std::f32::consts::FRAC_1_SQRT_2;
        assert!((c.left[0] - k).abs() < 1e-3 && (c.right[0] - k).abs() < 1e-3);
        // Panorama total a la derecha.
        let r = render(vec![base(1.0, 1.0, false, false)]);
        assert!(r.left[0].abs() < 1e-6 && (r.right[0] - 1.0).abs() < 1e-6);
        // -6 dB.
        let g = render(vec![base(db_to_gain(-6.0), -1.0, false, false)]);
        assert!((g.left[0] - 0.501).abs() < 1e-3);
        // Mute silencia; solo deja sonar solo la pista en solo.
        let m = render(vec![
            base(1.0, -1.0, true, false),
            base(1.0, -1.0, false, false),
        ]);
        assert!((m.left[0] - 1.0).abs() < 1e-6);
        let s = render(vec![
            base(1.0, -1.0, false, true),
            base(0.5, -1.0, false, false),
        ]);
        assert!((s.left[0] - 1.0).abs() < 1e-6);
        assert_eq!(db_to_gain(-96.0), 0.0);
    }
}
