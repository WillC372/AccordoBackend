//! Informe de estudio de una parte: registro, tesitura, densidad, saltos y
//! una estimación heurística de dificultad con recomendaciones de práctica.
//!
//! Límites honestos: la dificultad es una heurística con cuatro factores
//! medibles (densidad de ataques, saltos, registro extremo y amplitud). No
//! conoce digitaciones, respiración, cambios de posición ni técnica
//! extendida, y no ha sido validada por pedagogos: sirve para orientar, no
//! para calificar.

use accordo_domain::{MeterMap, NoteEvent, Part, TempoMap, Tick, instruments};
use serde::Serialize;
use uuid::Uuid;

/// Ventana (segundos) para buscar el pasaje más denso.
pub const WINDOW_SECONDS: f64 = 2.0;
/// Ataques por segundo a partir de los cuales se sugiere estudiar más lento.
pub const COMFORTABLE_NPS: f64 = 4.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Passage {
    pub start: Tick,
    pub end: Tick,
    /// Inicio en segundos (para reproducirlo desde ahí).
    pub start_seconds: f64,
    /// Compases (desde 1) que abarca, inclusive.
    pub first_bar: u32,
    pub last_bar: u32,
    pub notes_per_second: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Difficulty {
    /// Nivel 1 (muy fácil) a 5 (muy difícil).
    pub level: u8,
    /// Puntaje 0..1 y sus componentes 0..1.
    pub score: f64,
    pub density: f64,
    pub leaps: f64,
    pub register: f64,
    pub span: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Recommendation {
    /// Notas fuera del registro del instrumento.
    OutOfRange { count: usize },
    /// Empezar más lento: tempo sugerido.
    SlowPractice { bpm: u32, original_bpm: u32 },
    /// Aislar el pasaje más denso.
    IsolatePassage { first_bar: u32, last_bar: u32 },
    /// Saltos grandes: practicar los intervalos por separado.
    Leaps { largest: u8, over_octave: usize },
    /// Mucho tiempo en los extremos del registro.
    ExtremeRegister { percent: u8 },
    /// Instrumento cuyos datos de registro no han sido validados.
    UnvalidatedInstrument,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PracticeReport {
    pub note_count: usize,
    pub duration_seconds: f64,
    /// Altura sonora más grave y más aguda (MIDI).
    pub lowest: Option<u8>,
    pub highest: Option<u8>,
    /// Tesitura: percentiles 10 y 90 de la altura ponderada por duración.
    pub tessitura: Option<(u8, u8)>,
    /// Registro del instrumento según el catálogo (MIDI).
    pub instrument_range: Option<(u8, u8)>,
    pub out_of_range: Vec<Uuid>,
    /// Ataques por segundo (un acorde cuenta como un ataque).
    pub average_nps: f64,
    pub hardest_passage: Option<Passage>,
    /// Salto melódico más grande entre ataques sucesivos (semitonos).
    pub largest_leap: u8,
    pub leaps_over_octave: usize,
    pub difficulty: Option<Difficulty>,
    pub recommendations: Vec<Recommendation>,
}

pub fn practice_report(part: &Part, tempo: &TempoMap, meter: &MeterMap) -> PracticeReport {
    let def = instruments::instrument(&part.instrument_id);
    let notes: Vec<&NoteEvent> = part.notes.iter().collect();
    let mut report = PracticeReport {
        note_count: notes.len(),
        duration_seconds: 0.0,
        lowest: None,
        highest: None,
        tessitura: None,
        instrument_range: def.map(|d| (d.low, d.high)),
        out_of_range: Vec::new(),
        average_nps: 0.0,
        hardest_passage: None,
        largest_leap: 0,
        leaps_over_octave: 0,
        difficulty: None,
        recommendations: Vec::new(),
    };
    if def.is_some_and(|d| d.needs_validation) {
        report
            .recommendations
            .push(Recommendation::UnvalidatedInstrument);
    }
    if notes.is_empty() {
        return report;
    }

    let midi: Vec<u8> = notes.iter().map(|n| n.pitch.midi()).collect();
    report.lowest = midi.iter().min().copied();
    report.highest = midi.iter().max().copied();
    report.tessitura = Some(weighted_percentiles(&notes));
    if let Some(d) = def {
        report.out_of_range = notes
            .iter()
            .filter(|n| !d.in_range(n.pitch.midi()))
            .map(|n| n.id)
            .collect();
    }

    // Ataques: un instante con varias notas cuenta una vez; la línea melódica
    // toma la nota más aguda de cada ataque.
    let mut onsets: Vec<(Tick, u8)> = Vec::new();
    for n in &notes {
        match onsets.last_mut() {
            Some((t, top)) if *t == n.start => *top = (*top).max(n.pitch.midi()),
            _ => onsets.push((n.start, n.pitch.midi())),
        }
    }
    let first = tempo.tick_to_seconds(notes[0].start);
    let end = notes
        .iter()
        .map(|n| Tick(n.start.0 + n.duration.0))
        .max()
        .unwrap_or(notes[0].start);
    let last = tempo.tick_to_seconds(end);
    report.duration_seconds = (last - first).max(0.0);
    report.average_nps = if report.duration_seconds > 0.0 {
        onsets.len() as f64 / report.duration_seconds
    } else {
        0.0
    };

    // Pasaje más denso: ventana deslizante de WINDOW_SECONDS sobre los ataques.
    let secs: Vec<f64> = onsets
        .iter()
        .map(|(t, _)| tempo.tick_to_seconds(*t))
        .collect();
    let (mut best, mut best_i, mut j) = (0usize, 0usize, 0usize);
    for i in 0..secs.len() {
        while j < secs.len() && secs[j] < secs[i] + WINDOW_SECONDS {
            j += 1;
        }
        if j - i > best {
            best = j - i;
            best_i = i;
        }
    }
    // Piezas más cortas que la ventana: se divide por su duración (mínimo 1 s).
    let peak_nps = best as f64 / WINDOW_SECONDS.min(report.duration_seconds.max(1.0));
    let p_start = onsets[best_i].0;
    let p_end = tempo
        .seconds_to_tick(secs[best_i] + WINDOW_SECONDS)
        .min(end);
    report.hardest_passage = Some(Passage {
        start: p_start,
        end: p_end,
        start_seconds: secs[best_i],
        first_bar: meter.to_bar_beat(p_start).bar,
        last_bar: meter.to_bar_beat(Tick(p_end.0.saturating_sub(1))).bar,
        notes_per_second: peak_nps,
    });

    for w in onsets.windows(2) {
        let leap = w[0].1.abs_diff(w[1].1);
        report.largest_leap = report.largest_leap.max(leap);
        if leap > 12 {
            report.leaps_over_octave += 1;
        }
    }

    // Registro extremo: fuera del 70 % central del registro del instrumento.
    let (extreme, span) = match def {
        Some(d) if d.high > d.low => {
            let width = (d.high - d.low) as f64;
            let lo = d.low as f64 + width * 0.15;
            let hi = d.high as f64 - width * 0.15;
            let n = midi
                .iter()
                .filter(|&&m| (m as f64) < lo || (m as f64) > hi)
                .count();
            let used = (report.highest.unwrap() - report.lowest.unwrap()) as f64;
            (n as f64 / midi.len() as f64, (used / width).min(1.0))
        }
        _ => (0.0, 0.0),
    };

    let density = ((peak_nps - 2.0) / 6.0).clamp(0.0, 1.0);
    let leaps = (((report.largest_leap as f64) - 5.0) / 14.0).clamp(0.0, 1.0) * 0.6
        + (report.leaps_over_octave as f64 / onsets.len() as f64 * 4.0).min(1.0) * 0.4;
    let register = (extreme * 2.0).min(1.0);
    let score = 0.45 * density + 0.25 * leaps + 0.2 * register + 0.1 * span;
    report.difficulty = Some(Difficulty {
        level: 1 + (score * 4.0).round() as u8,
        score,
        density,
        leaps,
        register,
        span,
    });

    // Recomendaciones (las más útiles primero).
    let recs = &mut report.recommendations;
    if !report.out_of_range.is_empty() {
        recs.insert(
            0,
            Recommendation::OutOfRange {
                count: report.out_of_range.len(),
            },
        );
    }
    if peak_nps > COMFORTABLE_NPS {
        let original = tempo.bpm_at(p_start);
        let suggested = ((original * COMFORTABLE_NPS / peak_nps) / 5.0).floor() * 5.0;
        recs.push(Recommendation::SlowPractice {
            bpm: suggested.max(30.0) as u32,
            original_bpm: original.round() as u32,
        });
        let p = report.hardest_passage.as_ref().unwrap();
        recs.push(Recommendation::IsolatePassage {
            first_bar: p.first_bar,
            last_bar: p.last_bar,
        });
    }
    if report.largest_leap > 9 {
        recs.push(Recommendation::Leaps {
            largest: report.largest_leap,
            over_octave: report.leaps_over_octave,
        });
    }
    if extreme >= 0.25 {
        recs.push(Recommendation::ExtremeRegister {
            percent: (extreme * 100.0).round() as u8,
        });
    }
    report
}

/// Percentiles 10 y 90 de la altura, ponderados por duración.
fn weighted_percentiles(notes: &[&NoteEvent]) -> (u8, u8) {
    let mut v: Vec<(u8, u64)> = notes
        .iter()
        .map(|n| (n.pitch.midi(), n.duration.0.max(1)))
        .collect();
    v.sort_unstable();
    let total: u64 = v.iter().map(|x| x.1).sum();
    let at = |q: f64| {
        let target = (total as f64 * q).ceil().max(1.0) as u64;
        let mut acc = 0;
        for (m, w) in &v {
            acc += w;
            if acc >= target {
                return *m;
            }
        }
        v.last().unwrap().0
    };
    (at(0.10), at(0.90))
}

#[cfg(test)]
mod tests {
    use super::*;
    use accordo_domain::{SpelledPitch, Step, TimeSignature};

    fn part(id: &str, notes: &[(u64, u64, Step, i8)]) -> Part {
        let mut p = instruments::instrument(id).unwrap().new_part();
        for &(start, dur, step, oct) in notes {
            p.insert_note(
                NoteEvent::new(
                    Tick(start),
                    Tick(dur),
                    SpelledPitch::new(step, 0, oct).unwrap(),
                )
                .unwrap(),
            );
        }
        p
    }

    fn maps(bpm: f64) -> (TempoMap, MeterMap) {
        (
            TempoMap::new(bpm).unwrap(),
            MeterMap::new(TimeSignature::new(4, 4).unwrap()),
        )
    }

    #[test]
    fn empty_part() {
        let (t, m) = maps(120.0);
        let r = practice_report(&part("strings.violin", &[]), &t, &m);
        assert_eq!(r.note_count, 0);
        assert!(r.difficulty.is_none());
        assert!(r.recommendations.is_empty());
    }

    #[test]
    fn simple_melody_is_easy() {
        // Negras a 60 BPM: un ataque por segundo, saltos de segunda.
        let (t, m) = maps(60.0);
        let steps = [Step::G, Step::A, Step::B, Step::C, Step::D];
        let notes: Vec<_> = steps
            .iter()
            .enumerate()
            .map(|(i, &s)| (i as u64 * 960, 960, s, if i < 3 { 4 } else { 5 }))
            .collect();
        let r = practice_report(&part("strings.violin", &notes), &t, &m);
        assert_eq!((r.lowest, r.highest), (Some(67), Some(74)));
        assert!((r.duration_seconds - 5.0).abs() < 1e-9);
        assert!((r.average_nps - 1.0).abs() < 1e-9);
        assert_eq!(r.largest_leap, 2);
        assert_eq!(r.difficulty.as_ref().unwrap().level, 1);
        assert!(r.recommendations.is_empty(), "{:?}", r.recommendations);
    }

    #[test]
    fn fast_passage_gets_slow_practice_and_bars() {
        // Compás 1 tranquilo; compás 3 en semicorcheas a 120 BPM (8 ataques/s).
        let (t, m) = maps(120.0);
        let mut notes = vec![(0, 3840, Step::C, 5)];
        for i in 0..16 {
            let step = [Step::C, Step::D, Step::E, Step::F][i % 4];
            notes.push((2 * 3840 + i as u64 * 240, 240, step, 5));
        }
        let r = practice_report(&part("woodwinds.flute", &notes), &t, &m);
        let p = r.hardest_passage.as_ref().unwrap();
        assert_eq!((p.first_bar, p.last_bar), (3, 3));
        assert!((p.start_seconds - 4.0).abs() < 1e-9);
        assert!(
            (p.notes_per_second - 8.0).abs() < 1e-9,
            "{}",
            p.notes_per_second
        );
        assert!(r.recommendations.contains(&Recommendation::SlowPractice {
            bpm: 60,
            original_bpm: 120
        }));
        assert!(r.recommendations.contains(&Recommendation::IsolatePassage {
            first_bar: 3,
            last_bar: 3
        }));
        assert!(r.difficulty.as_ref().unwrap().level >= 3);
    }

    #[test]
    fn range_leaps_and_chords() {
        // Quena (Sol4–): Do4 fuera de registro; salto de más de una octava.
        let (t, m) = maps(60.0);
        let r = practice_report(
            &part(
                "andean.quena",
                &[(0, 960, Step::C, 4), (960, 960, Step::E, 5)],
            ),
            &t,
            &m,
        );
        assert_eq!(r.out_of_range.len(), 1);
        assert_eq!(
            r.recommendations[0],
            Recommendation::OutOfRange { count: 1 }
        );
        assert_eq!((r.largest_leap, r.leaps_over_octave), (16, 1));
        assert!(
            r.recommendations
                .iter()
                .any(|x| matches!(x, Recommendation::Leaps { largest: 16, .. }))
        );
        // Un acorde es un solo ataque y la melodía sigue la voz superior.
        let r = practice_report(
            &part(
                "keys.piano",
                &[
                    (0, 960, Step::C, 4),
                    (0, 960, Step::E, 4),
                    (0, 960, Step::G, 4),
                    (960, 960, Step::A, 4),
                ],
            ),
            &t,
            &m,
        );
        assert_eq!(r.largest_leap, 2);
        assert!((r.average_nps - 1.0).abs() < 1e-9);
    }

    #[test]
    fn tessitura_is_duration_weighted() {
        // Una nota aguda muy corta no mueve la tesitura.
        let (t, m) = maps(60.0);
        let mut notes: Vec<_> = (0..9).map(|i| (i * 960, 960, Step::A, 4)).collect();
        notes.push((9 * 960, 60, Step::A, 6));
        let r = practice_report(&part("strings.violin", &notes), &t, &m);
        assert_eq!(r.tessitura, Some((69, 69)));
        assert_eq!(r.highest, Some(93));
    }
}
