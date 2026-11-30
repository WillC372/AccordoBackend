//! Importación y exportación: MIDI estándar (SMF 0/1) y WAV.
//!
//! Limitaciones del formato MIDI (documentadas para el usuario): no guarda el
//! deletreo de las notas (Do♯ y Re♭ son la misma tecla), ni claves, ni
//! articulaciones visuales. Al importar, el deletreo se reconstruye según la
//! tonalidad.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use accordo_domain::instruments::{self, Family};
use accordo_domain::{
    KeyChange, KeySignature, MeterChange, Mode, NoteEvent, PPQ, Project, SpelledPitch, TempoChange,
    Tick, TimeSignature, Track,
};
use midly::num::{u4, u7, u15, u24, u28};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use thiserror::Error;

/// Alias histórico.
pub type ImportedMidi = ImportedScore;

pub mod musicxml;

#[derive(Debug, Error)]
pub enum InteropError {
    #[error("invalid MIDI file: {0}")]
    Midi(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("WAV error: {0}")]
    Wav(String),
}

impl InteropError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Midi(_) => "interop.invalid_midi",
            Self::Unsupported(_) => "interop.unsupported",
            Self::Io(_) => "interop.io",
            Self::Wav(_) => "interop.wav",
        }
    }
}

const PERCUSSION_CHANNEL: u8 = 9;

fn is_percussion(instrument_id: &str) -> bool {
    instruments::instrument(instrument_id).is_some_and(|d| d.family == Family::Percussion)
        || (instruments::instrument(instrument_id)
            .is_some_and(|d| d.staves == [accordo_domain::Clef::PERCUSSION]))
}

fn to_track<'a>(events: &mut [(u64, u8, TrackEventKind<'a>)]) -> Vec<TrackEvent<'a>> {
    // Orden estable por tic y prioridad (metas, note-off, program, note-on).
    events.sort_by_key(|e| (e.0, e.1));
    let mut last = 0u64;
    let mut out: Vec<TrackEvent> = events
        .iter()
        .map(|(tick, _, kind)| {
            let delta = (*tick - last).min(0x0FFF_FFFF) as u32;
            last = *tick;
            TrackEvent {
                delta: u28::new(delta),
                kind: *kind,
            }
        })
        .collect();
    out.push(TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });
    out
}

/// Exporta las pistas de instrumento del proyecto a un MIDI de tipo 1.
pub fn export_midi(project: &Project) -> Result<Vec<u8>, InteropError> {
    let mut smf = Smf::new(Header::new(
        Format::Parallel,
        Timing::Metrical(u15::new(PPQ as u16)),
    ));

    // Pista de director: nombre, tempos, compases, tonalidades.
    let mut conductor: Vec<(u64, u8, TrackEventKind<'_>)> = vec![(
        0,
        0,
        TrackEventKind::Meta(MetaMessage::TrackName(project.title.as_bytes())),
    )];
    for c in project.tempo.changes() {
        let us = (60_000_000.0 / c.bpm).round().clamp(1.0, 16_777_215.0) as u32;
        conductor.push((
            c.at.0,
            0,
            TrackEventKind::Meta(MetaMessage::Tempo(u24::new(us))),
        ));
    }
    for c in project.meter.changes() {
        let tick = project.meter.bar_start(c.bar).0;
        let pow = c.signature.denominator.trailing_zeros() as u8;
        conductor.push((
            tick,
            0,
            TrackEventKind::Meta(MetaMessage::TimeSignature(
                c.signature.numerator,
                pow,
                24,
                8,
            )),
        ));
    }
    for c in project.keys.changes() {
        let minor = matches!(
            c.key.mode,
            Mode::Minor | Mode::Dorian | Mode::Phrygian | Mode::Locrian
        );
        conductor.push((
            c.at.0,
            0,
            TrackEventKind::Meta(MetaMessage::KeySignature(c.key.fifths, minor)),
        ));
    }
    smf.tracks.push(to_track(&mut conductor));

    let mut next_channel = 0u8;
    for t in &project.tracks {
        let Some(part) = &t.part else { continue };
        let channel = if is_percussion(&part.instrument_id) {
            PERCUSSION_CHANNEL
        } else {
            let c = next_channel;
            next_channel = (next_channel + 1) % 16;
            if next_channel == PERCUSSION_CHANNEL {
                next_channel += 1;
            }
            c
        };
        let ch = u4::new(channel);
        let program = instruments::instrument(&part.instrument_id).map_or(0, |d| d.gm_program);
        let mut events: Vec<(u64, u8, TrackEventKind<'_>)> = vec![
            (
                0,
                0,
                TrackEventKind::Meta(MetaMessage::TrackName(t.name.as_bytes())),
            ),
            (
                0,
                2,
                TrackEventKind::Midi {
                    channel: ch,
                    message: MidiMessage::ProgramChange {
                        program: u7::new(program),
                    },
                },
            ),
        ];
        for n in &part.notes {
            let key = u7::new(n.pitch.midi());
            events.push((
                n.start.0,
                3,
                TrackEventKind::Midi {
                    channel: ch,
                    message: MidiMessage::NoteOn {
                        key,
                        vel: u7::new(n.velocity.clamp(1, 127)),
                    },
                },
            ));
            events.push((
                n.start.0 + n.duration.0,
                1,
                TrackEventKind::Midi {
                    channel: ch,
                    message: MidiMessage::NoteOff {
                        key,
                        vel: u7::new(0),
                    },
                },
            ));
        }
        smf.tracks.push(to_track(&mut events));
    }
    let mut bytes = Vec::new();
    smf.write_std(&mut bytes)
        .map_err(|e| InteropError::Midi(e.to_string()))?;
    Ok(bytes)
}

/// Resultado de importar MIDI o MusicXML: mapas de tiempo y pistas nuevas.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedScore {
    pub tempo: Vec<TempoChange>,
    pub meter: Vec<MeterChange>,
    pub keys: Vec<KeyChange>,
    pub tracks: Vec<Track>,
    /// Autores declarados en el archivo: («composer», «lyricist»…, nombre).
    pub creators: Vec<(String, String)>,
}

/// Instrumento del catálogo para un programa General MIDI.
fn instrument_for(program: u8, channel: u8) -> &'static instruments::InstrumentDef {
    if channel == PERCUSSION_CHANNEL {
        return instruments::instrument("percussion.drums").expect("catalog has drums");
    }
    instruments::CATALOG
        .iter()
        .find(|d| {
            d.gm_program == program && !d.id.starts_with("andean.") && d.family != Family::Voice
        })
        .or_else(|| {
            instruments::CATALOG
                .iter()
                .find(|d| d.gm_program == program)
        })
        .unwrap_or_else(|| instruments::instrument("keys.piano").expect("catalog has piano"))
}

/// Importa un archivo MIDI (tipo 0 o 1, división métrica).
pub fn import_midi(bytes: &[u8]) -> Result<ImportedScore, InteropError> {
    let smf = Smf::parse(bytes).map_err(|e| InteropError::Midi(e.to_string()))?;
    let tpq = match smf.header.timing {
        Timing::Metrical(t) if t.as_int() > 0 => t.as_int() as u64,
        _ => return Err(InteropError::Unsupported("SMPTE timecode division".into())),
    };
    let scale = |t: u64| t * PPQ as u64 / tpq;

    let mut tempo: BTreeMap<u64, f64> = BTreeMap::new();
    let mut sigs: BTreeMap<u64, TimeSignature> = BTreeMap::new();
    let mut keys: BTreeMap<u64, KeySignature> = BTreeMap::new();
    // (pista, canal) → (nombre, programa, notas)
    struct Group {
        name: Option<String>,
        program: u8,
        notes: Vec<(u64, u64, u8, u8)>,
    }
    let mut groups: BTreeMap<(usize, u8), Group> = BTreeMap::new();

    for (ti, track) in smf.tracks.iter().enumerate() {
        let mut tick = 0u64;
        let mut name: Option<String> = None;
        let mut programs: HashMap<u8, u8> = HashMap::new();
        let mut open: HashMap<(u8, u8), Vec<(u64, u8)>> = HashMap::new();
        for ev in track {
            tick += ev.delta.as_int() as u64;
            let at = scale(tick);
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(us)) if us.as_int() > 0 => {
                    tempo.insert(at, (60_000_000.0 / us.as_int() as f64).clamp(1.0, 1000.0));
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(num, pow, _, _)) => {
                    if let Ok(sig) =
                        TimeSignature::new(num, 1u8.checked_shl(pow as u32).unwrap_or(4))
                    {
                        sigs.insert(at, sig);
                    }
                }
                TrackEventKind::Meta(MetaMessage::KeySignature(fifths, minor)) => {
                    let mode = if minor { Mode::Minor } else { Mode::Major };
                    if let Ok(k) = KeySignature::new(fifths.clamp(-7, 7), mode) {
                        keys.insert(at, k);
                    }
                }
                TrackEventKind::Meta(MetaMessage::TrackName(n)) if name.is_none() => {
                    let s = String::from_utf8_lossy(n).trim().to_string();
                    if !s.is_empty() {
                        name = Some(s.chars().take(80).collect());
                    }
                }
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    match message {
                        MidiMessage::ProgramChange { program } => {
                            programs.insert(ch, program.as_int());
                        }
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                            open.entry((ch, key.as_int()))
                                .or_default()
                                .push((at, vel.as_int()));
                        }
                        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                            if let Some(stack) = open.get_mut(&(ch, key.as_int())) {
                                if !stack.is_empty() {
                                    let (start, vel) = stack.remove(0);
                                    let g = groups.entry((ti, ch)).or_insert_with(|| Group {
                                        name: None,
                                        program: 0,
                                        notes: Vec::new(),
                                    });
                                    g.notes.push((
                                        start,
                                        at.saturating_sub(start).max(1),
                                        key.as_int(),
                                        vel,
                                    ));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // Notas sin final: se cierran en el último evento de la pista.
        let end = scale(tick);
        for ((ch, key), stack) in open {
            for (start, vel) in stack {
                let g = groups.entry((ti, ch)).or_insert_with(|| Group {
                    name: None,
                    program: 0,
                    notes: Vec::new(),
                });
                g.notes
                    .push((start, end.saturating_sub(start).max(1), key, vel));
            }
        }
        for ((t2, ch), g) in groups.iter_mut() {
            if *t2 == ti {
                g.name = name.clone();
                g.program = programs.get(ch).copied().unwrap_or(0);
            }
        }
    }

    let tempo_changes = if tempo.is_empty() {
        vec![TempoChange {
            at: Tick(0),
            bpm: 120.0,
        }]
    } else {
        let mut v: Vec<TempoChange> = tempo
            .iter()
            .map(|(&at, &bpm)| TempoChange { at: Tick(at), bpm })
            .collect();
        v[0].at = Tick(0);
        v
    };

    // Compases: convertir tics a número de compás.
    let mut meter = Vec::new();
    let (mut bar, mut bar_tick, mut current) = (0u32, 0u64, TimeSignature::new(4, 4).expect("4/4"));
    for (&at, &sig) in &sigs {
        if at > bar_tick {
            bar += ((at - bar_tick) / current.bar_ticks()) as u32;
        }
        bar_tick = at;
        current = sig;
        meter.push(MeterChange {
            bar,
            signature: sig,
        });
    }
    if meter.first().is_none_or(|m| m.bar != 0) {
        meter.insert(
            0,
            MeterChange {
                bar: 0,
                signature: TimeSignature::new(4, 4).expect("4/4"),
            },
        );
    }
    meter.dedup_by_key(|m| m.bar);

    let mut key_changes: Vec<KeyChange> = keys
        .iter()
        .map(|(&at, &key)| KeyChange {
            at: Tick(at),
            key,
            confidence: None,
        })
        .collect();
    if key_changes.first().is_none_or(|k| k.at != Tick(0)) {
        let first = key_changes
            .first()
            .map_or(KeySignature::c_major(), |k| k.key);
        key_changes.insert(
            0,
            KeyChange {
                at: Tick(0),
                key: first,
                confidence: None,
            },
        );
    }
    let key_at = |t: u64| {
        key_changes
            .iter()
            .rev()
            .find(|k| k.at.0 <= t)
            .map_or(KeySignature::c_major(), |k| k.key)
    };

    let mut tracks = Vec::new();
    for ((_, ch), g) in groups {
        if g.notes.is_empty() {
            continue;
        }
        let def = instrument_for(g.program, ch);
        let mut part = def.new_part();
        for (start, dur, key, vel) in g.notes {
            let mut note = NoteEvent::new(
                Tick(start),
                Tick(dur),
                SpelledPitch::spell_midi(key, key_at(start)),
            )
            .map_err(|e| InteropError::Midi(e.to_string()))?;
            note.velocity = vel.clamp(1, 127);
            note.staff = u8::from(part.staves.len() > 1 && key < 60);
            part.insert_note(note);
        }
        let name = g.name.unwrap_or_else(|| def.name_es.to_string());
        let mut track = Track::new_instrument(name, part);
        track.color = (tracks.len() % 8) as u8;
        tracks.push(track);
    }
    Ok(ImportedScore {
        tempo: tempo_changes,
        meter,
        keys: key_changes,
        tracks,
        creators: Vec::new(),
    })
}

/// Escribe audio estéreo como WAV PCM de 24 bits.
pub fn write_wav(
    path: &Path,
    left: &[f32],
    right: &[f32],
    sample_rate: u32,
) -> Result<(), InteropError> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let tmp = path.with_extension("wav.partial");
    let mut w =
        hound::WavWriter::create(&tmp, spec).map_err(|e| InteropError::Wav(e.to_string()))?;
    const MAX: f32 = 8_388_607.0;
    for (l, r) in left.iter().zip(right) {
        for s in [l, r] {
            w.write_sample((s.clamp(-1.0, 1.0) * MAX).round() as i32)
                .map_err(|e| InteropError::Wav(e.to_string()))?;
        }
    }
    w.finalize().map_err(|e| InteropError::Wav(e.to_string()))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests;
