//! Cambio de ritmo de una canción y mezcla de ritmos.
//!
//! La canción se divide en secciones de compases; cada sección puede tomar
//! el bajo, el acorde y la percusión de plantillas distintas (mezcla por
//! capas) y cada sección puede tener un ritmo distinto (mezcla por
//! secciones). El compás de la sección pasa a ser el de sus plantillas y la
//! melodía se reacomoda pulso a pulso (o compás a compás si cambia el
//! número de pulsos). Los acordes se calculan de la melodía original.

use std::collections::BTreeMap;

use accordo_analysis::harmony::{self, ChordChoice, Quality};
use accordo_domain::{
    KeyChange, KeyMap, NoteEvent, NoteStatus, Part, Project, SpelledPitch, Tick, TimeSignature,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{BassDegree, RhythmPattern, StyleError};

/// Compás compuesto (6/8, 9/8, 12/8…): el pulso es de tres unidades.
pub fn is_compound(sig: TimeSignature) -> bool {
    sig.numerator % 3 == 0 && sig.numerator > 3 && sig.denominator >= 8
}

fn beat_ticks(sig: TimeSignature) -> u64 {
    sig.beat_ticks() * if is_compound(sig) { 3 } else { 1 }
}

fn beats(sig: TimeSignature) -> u64 {
    sig.bar_ticks() / beat_ticks(sig)
}

/// Sección de compases `[start_bar, end_bar)` y la plantilla de cada capa.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub start_bar: u32,
    pub end_bar: u32,
    pub bass: Option<Uuid>,
    pub harmony: Option<Uuid>,
    pub percussion: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantize {
    /// Proporción exacta (de 6/8 a 2/4 las corcheas quedan en tresillo).
    Exact,
    /// Ajusta a la rejilla de semicorcheas del compás nuevo.
    Sixteenth,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertOptions {
    pub quantize: Quantize,
    /// Mantiene la duración del pulso al cambiar de compás (6/8 a 2/4: el
    /// pulso de negra con puntillo dura lo mismo que la nueva negra).
    pub keep_beat_duration: bool,
    /// Acordes por compás (1 o 2).
    pub chords_per_bar: u8,
    pub bass_range: (u8, u8),
    pub harmony_range: (u8, u8),
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            quantize: Quantize::Exact,
            keep_beat_duration: true,
            chords_per_bar: 1,
            bass_range: (28, 55),
            harmony_range: (52, 76),
        }
    }
}

/// Resultado: el mapa de compases, tempo y tonalidades nuevo, la melodía
/// reacomodada y las capas del acompañamiento.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    pub meter: Vec<(u32, TimeSignature)>,
    pub tempo: Vec<(Tick, f64)>,
    pub keys: Vec<KeyChange>,
    pub melody: Vec<NoteEvent>,
    pub bass: Vec<NoteEvent>,
    pub harmony: Vec<NoteEvent>,
    pub percussion: Vec<NoteEvent>,
    pub chords: Vec<ChordChoice>,
}

/// Correspondencia entre la línea de tiempo original y la nueva, compás a compás.
struct Timeline {
    old_starts: Vec<u64>,
    new_starts: Vec<u64>,
    old_sigs: Vec<TimeSignature>,
    new_sigs: Vec<TimeSignature>,
}

impl Timeline {
    fn bar_of(&self, t: u64) -> usize {
        let n = self.old_sigs.len();
        match self.old_starts[..n].binary_search(&t) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1).min(n - 1),
        }
    }

    fn changed(&self, b: usize) -> bool {
        self.old_sigs[b] != self.new_sigs[b]
    }

    fn map(&self, t: u64) -> u64 {
        let b = self.bar_of(t);
        let off = t - self.old_starts[b];
        let (os, ns) = (self.old_sigs[b], self.new_sigs[b]);
        let new_off = if os == ns {
            off
        } else if beats(os) == beats(ns) {
            let (ob, nb) = (beat_ticks(os), beat_ticks(ns));
            (off / ob) * nb + ((off % ob) as u128 * nb as u128 / ob as u128) as u64
        } else {
            (off as u128 * ns.bar_ticks() as u128 / os.bar_ticks() as u128) as u64
        };
        self.new_starts[b] + new_off
    }

    /// Ajusta `t` (nuevo) a la rejilla de semicorcheas de su compás si cambió.
    fn quantize(&self, t: u64) -> u64 {
        let b = match self.new_starts[..self.new_sigs.len()].binary_search(&t) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1).min(self.new_sigs.len() - 1),
        };
        if !self.changed(b) {
            return t;
        }
        let ns = self.new_sigs[b];
        let step = beat_ticks(ns) / if is_compound(ns) { 6 } else { 4 };
        let off = t - self.new_starts[b];
        self.new_starts[b] + (off + step / 2) / step * step
    }

    fn step_at(&self, t: u64) -> u64 {
        let b = match self.new_starts[..self.new_sigs.len()].binary_search(&t) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1).min(self.new_sigs.len() - 1),
        };
        let ns = self.new_sigs[b];
        beat_ticks(ns) / if is_compound(ns) { 6 } else { 4 }
    }
}

/// Convierte la melodía `melody` según las secciones y genera el acompañamiento.
pub fn convert(
    project: &Project,
    melody: &Part,
    sections: &[Section],
    patterns: &[RhythmPattern],
    options: &ConvertOptions,
) -> Result<Conversion, StyleError> {
    let find = |id: Option<Uuid>| -> Result<Option<&RhythmPattern>, StyleError> {
        id.map(|id| {
            patterns
                .iter()
                .find(|p| p.id == id)
                .ok_or(StyleError::PatternNotFound(id))
        })
        .transpose()
    };
    // Secciones válidas, sin solaparse, y el compás de cada una.
    let mut ordered: Vec<&Section> = sections.iter().collect();
    ordered.sort_by_key(|s| s.start_bar);
    let mut resolved = Vec::new();
    let mut last_end = 0;
    for s in ordered {
        if s.end_bar <= s.start_bar || s.end_bar > 2000 {
            return Err(StyleError::InvalidSection(format!(
                "bars {}..{} are not a valid range",
                s.start_bar, s.end_bar
            )));
        }
        if s.start_bar < last_end {
            return Err(StyleError::InvalidSection("sections overlap".into()));
        }
        last_end = s.end_bar;
        let layers = [find(s.bass)?, find(s.harmony)?, find(s.percussion)?];
        let mut meter = None;
        for p in layers.iter().flatten() {
            p.validate()?;
            match meter {
                None => meter = Some(p.meter),
                Some(m) if m != p.meter => {
                    return Err(StyleError::InvalidSection(format!(
                        "bars {}..{}: layers use different meters ({}/{} and {}/{})",
                        s.start_bar,
                        s.end_bar,
                        m.numerator,
                        m.denominator,
                        p.meter.numerator,
                        p.meter.denominator
                    )));
                }
                _ => {}
            }
        }
        let Some(meter) = meter else {
            return Err(StyleError::InvalidSection(format!(
                "bars {}..{} have no pattern",
                s.start_bar, s.end_bar
            )));
        };
        resolved.push((s, layers, meter));
    }

    // Línea de tiempo: compases que cubren la melodía y las secciones.
    let end = melody
        .notes
        .iter()
        .map(|n| n.start.0 + n.duration.0)
        .max()
        .unwrap_or(0);
    let mut n = last_end as usize;
    while project.meter.bar_start(n as u32).0 < end {
        n += 1;
    }
    let n = n.max(1);
    let old_sigs: Vec<TimeSignature> = (0..n as u32)
        .map(|b| project.meter.signature_at_bar(b))
        .collect();
    let mut new_sigs = old_sigs.clone();
    for (s, _, meter) in &resolved {
        for b in s.start_bar..s.end_bar {
            if (b as usize) < n {
                new_sigs[b as usize] = *meter;
            }
        }
    }
    let old_starts: Vec<u64> = (0..=n as u32)
        .map(|b| project.meter.bar_start(b).0)
        .collect();
    let mut new_starts = vec![0u64];
    for sig in &new_sigs {
        new_starts.push(new_starts.last().unwrap() + sig.bar_ticks());
    }
    let tl = Timeline {
        old_starts,
        new_starts,
        old_sigs,
        new_sigs,
    };
    let quantize = |t: u64| match options.quantize {
        Quantize::Exact => t,
        Quantize::Sixteenth => tl.quantize(t),
    };

    // Mapa de compases nuevo (y vuelta al original tras el último compás).
    let mut meter = Vec::new();
    for (b, sig) in tl.new_sigs.iter().enumerate() {
        if b == 0 || tl.new_sigs[b - 1] != *sig {
            meter.push((b as u32, *sig));
        }
    }
    let after = project.meter.signature_at_bar(n as u32);
    if tl.new_sigs[n - 1] != after {
        meter.push((n as u32, after));
    }
    // Más allá de la tabla, la línea nueva sigue con el compás original.
    let map = |t: u64| -> u64 {
        if t >= tl.old_starts[n] {
            tl.new_starts[n] + (t - tl.old_starts[n])
        } else {
            tl.map(t)
        }
    };

    // Tempo: se conserva y, si se pide, se escala para mantener el pulso.
    let ratio = |b: usize| -> f64 {
        if options.keep_beat_duration && tl.changed(b) {
            beat_ticks(tl.new_sigs[b]) as f64 / beat_ticks(tl.old_sigs[b]) as f64
        } else {
            1.0
        }
    };
    let mut tempo: BTreeMap<u64, f64> = BTreeMap::new();
    for b in 0..n {
        if b == 0 || ratio(b) != ratio(b - 1) {
            let bpm = project.tempo.bpm_at(Tick(tl.old_starts[b])) * ratio(b);
            tempo.insert(tl.new_starts[b], bpm);
        }
    }
    if ratio(n - 1) != 1.0 {
        tempo.insert(
            tl.new_starts[n],
            project.tempo.bpm_at(Tick(tl.old_starts[n])),
        );
    }
    for c in project.tempo.changes() {
        let b = tl.bar_of(c.at.0);
        let r = if c.at.0 >= tl.old_starts[n] {
            1.0
        } else {
            ratio(b)
        };
        tempo.insert(map(c.at.0), c.bpm * r);
    }
    let tempo: Vec<(Tick, f64)> = tempo
        .into_iter()
        .map(|(t, bpm)| (Tick(t), bpm.clamp(10.0, 400.0)))
        .collect();

    let keys: Vec<KeyChange> = project
        .keys
        .changes()
        .iter()
        .map(|k| KeyChange {
            at: Tick(map(k.at.0)),
            ..*k
        })
        .collect();
    let new_keys = KeyMap::from_changes(keys.clone())?;

    // Melodía reacomodada.
    let mut out_melody = Vec::with_capacity(melody.notes.len());
    for note in &melody.notes {
        let s = quantize(map(note.start.0));
        let mut e = quantize(map(note.start.0 + note.duration.0));
        if e <= s {
            e = s + tl.step_at(s);
        }
        let mut copy = note.clone();
        copy.id = Uuid::new_v4();
        copy.start = Tick(s);
        copy.duration = Tick(e - s);
        copy.tie_to_next = false;
        copy.slur_to = None;
        out_melody.push(copy);
    }
    // Las ligaduras de expresión se trasladan a las notas nuevas.
    for (i, note) in melody.notes.iter().enumerate() {
        if let Some(to) = note.slur_to {
            if let Some(j) = melody.notes.iter().position(|m| m.id == to) {
                out_melody[i].slur_to = Some(out_melody[j].id);
            }
        }
    }

    // Acordes de la melodía original, llevados a la línea nueva.
    let chords: Vec<ChordChoice> = harmony::harmonize(
        melody,
        &project.keys,
        &project.meter,
        options.chords_per_bar.clamp(1, 2),
    )
    .into_iter()
    .map(|c| ChordChoice {
        start: Tick(map(c.start.0)),
        end: Tick(map(c.end.0)),
        ..c
    })
    .collect();

    // Acompañamiento por sección y por capa.
    let (mut bass, mut chords_out, mut drums) = (Vec::new(), Vec::new(), Vec::new());
    let mut prev_center: Option<f64> = None;
    for (s, [bass_p, harm_p, perc_p], _) in &resolved {
        let sec_end = tl.new_starts[(s.end_bar as usize).min(n)];
        for b in s.start_bar..s.end_bar {
            let b = b as usize;
            if b >= n {
                break;
            }
            let bar_start = tl.new_starts[b];
            let rel = (b - s.start_bar as usize) as u64;
            let window = |p: &RhythmPattern| {
                let off = (rel % p.bars as u64) * p.bar_ticks();
                (off, off + p.bar_ticks())
            };
            let chord_at = |t: u64| {
                chords
                    .iter()
                    .rev()
                    .find(|c| c.start.0 <= t)
                    .or_else(|| chords.first())
            };
            let note = |t: u64, dur: u64, midi: u8, vel: u8, staff: u8| {
                let dur = dur.min(sec_end.saturating_sub(t));
                if dur == 0 {
                    return None;
                }
                let key = new_keys.key_at(Tick(t));
                let mut n =
                    NoteEvent::new(Tick(t), Tick(dur), SpelledPitch::spell_midi(midi, key)).ok()?;
                n.velocity = vel.clamp(1, 127);
                n.status = NoteStatus::Automatic;
                n.staff = staff;
                Some(n)
            };
            if let Some(p) = bass_p {
                let (from, to) = window(p);
                for h in p
                    .bass
                    .iter()
                    .filter(|h| (from..to).contains(&(h.at as u64)))
                {
                    let t = bar_start + h.at as u64 - from;
                    let Some(c) = chord_at(t) else { continue };
                    let root = c.root.midi() % 12;
                    let (lo, hi) = options.bass_range;
                    let mut base = lo as i32 + ((root as i32 - lo as i32).rem_euclid(12));
                    let degree = h.degree;
                    if degree == BassDegree::LowFifth {
                        base += 12;
                    }
                    let mut m = base
                        + degree.semitones(
                            c.quality == Quality::Minor,
                            c.quality == Quality::Diminished,
                        );
                    while m > hi as i32 {
                        m -= 12;
                    }
                    while m < lo as i32 {
                        m += 12;
                    }
                    if m > hi as i32 {
                        continue;
                    }
                    bass.extend(note(t, h.dur as u64, m as u8, h.velocity, 0));
                }
            }
            if let Some(p) = harm_p {
                let (from, to) = window(p);
                for h in p
                    .harmony
                    .iter()
                    .filter(|h| (from..to).contains(&(h.at as u64)))
                {
                    let t = bar_start + h.at as u64 - from;
                    let Some(c) = chord_at(t) else { continue };
                    let key = new_keys.key_at(c.start);
                    let (tones, _) = harmony::triad(key, c.degree);
                    let (lo, hi) = options.harmony_range;
                    let target = prev_center.unwrap_or((lo as f64 + hi as f64) / 2.0);
                    let voicing = harmony::closest_voicing(&tones, target, lo, hi);
                    prev_center = Some(voicing.iter().map(|&m| m as f64).sum::<f64>() / 3.0);
                    for m in voicing {
                        chords_out.extend(note(t, h.dur as u64, m, h.velocity, 0));
                    }
                }
            }
            if let Some(p) = perc_p {
                let (from, to) = window(p);
                for h in p
                    .percussion
                    .iter()
                    .filter(|h| (from..to).contains(&(h.at as u64)))
                {
                    let t = bar_start + h.at as u64 - from;
                    drums.extend(note(t, h.dur as u64, h.key, h.velocity, 0));
                }
            }
        }
    }

    Ok(Conversion {
        meter,
        tempo,
        keys,
        melody: out_melody,
        bass,
        harmony: chords_out,
        percussion: drums,
        chords,
    })
}

#[cfg(test)]
mod tests;
