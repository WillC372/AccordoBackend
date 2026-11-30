//! Herramientas de arreglo: segunda voz (terceras o sextas paralelas
//! diatónicas, como la del requinto o los dúos andinos).
//!
//! Reglas, no IA: cada nota se mueve por grados de la escala de la
//! tonalidad vigente; en notas largas o en el inicio de un acorde, si la
//! nota resultante no pertenece al acorde, se prueba, en este orden, la
//! tercera, la sexta, la cuarta y la quinta (las consonancias del dúo
//! primero) y se toma la primera que sea nota del acorde. La segunda voz
//! nunca cruza la melodía. Todo cambio se cuenta en el informe.

use accordo_analysis::harmony::{self, ChordChoice};
use accordo_domain::{KeyMap, KeySignature, NoteEvent, NoteStatus, SpelledPitch, Step};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceInterval {
    ThirdBelow,
    SixthBelow,
    ThirdAbove,
}

impl VoiceInterval {
    /// Grados (pasos de letra) respecto a la melodía.
    fn steps(self) -> i32 {
        match self {
            Self::ThirdBelow => -2,
            Self::SixthBelow => -5,
            Self::ThirdAbove => 2,
        }
    }

    /// Alternativas, en orden, cuando la nota no está en el acorde.
    fn alternatives(self) -> &'static [i32] {
        match self {
            Self::ThirdBelow | Self::SixthBelow => &[-2, -5, -3, -4],
            Self::ThirdAbove => &[2, 3, 4],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondVoiceReport {
    /// Notas en el intervalo pedido.
    pub parallel: usize,
    /// Notas cambiadas a otra nota del acorde (y a qué distancia).
    pub adjusted: usize,
    /// Notas sin segunda voz (fuera del registro del instrumento).
    pub skipped: usize,
}

/// Mueve `p` `steps` grados por la escala de `key`.
pub fn diatonic_shift(p: SpelledPitch, steps: i32, key: KeySignature) -> Option<SpelledPitch> {
    let idx = p.octave as i32 * 7 + p.step.index() + steps;
    let step = Step::from_index(idx);
    let octave = idx.div_euclid(7);
    SpelledPitch::new(step, key.alter_for(step), i8::try_from(octave).ok()?).ok()
}

/// Segunda voz para `melody` dentro del registro `[lo, hi]`.
pub fn second_voice(
    melody: &[NoteEvent],
    keys: &KeyMap,
    chords: &[ChordChoice],
    interval: VoiceInterval,
    (lo, hi): (u8, u8),
) -> (Vec<NoteEvent>, SecondVoiceReport) {
    let mut report = SecondVoiceReport::default();
    let mut out = Vec::new();
    // Melodía: la nota más aguda de cada instante.
    let mut ordered: Vec<&NoteEvent> = melody.iter().collect();
    ordered.sort_by_key(|n| (n.start, std::cmp::Reverse(n.pitch.midi())));
    ordered.dedup_by_key(|n| n.start);
    for n in ordered {
        let key = keys.key_at(n.start);
        let chord = chords.iter().rev().find(|c| c.start.0 <= n.start.0);
        let tones = chord.map(|c| harmony::triad(keys.key_at(c.start), c.degree).0);
        let structural = n.duration.0 >= 960 || chord.is_some_and(|c| c.start == n.start);
        let fits = |p: &SpelledPitch| {
            let m = p.midi();
            let below = interval != VoiceInterval::ThirdAbove;
            (lo..=hi).contains(&m)
                && if below {
                    m < n.pitch.midi()
                } else {
                    m > n.pitch.midi()
                }
        };
        let in_chord = |p: &SpelledPitch| tones.is_none_or(|t| t.contains(&(p.midi() % 12)));
        let mut pick = diatonic_shift(n.pitch, interval.steps(), key).filter(&fits);
        let mut adjusted = false;
        if structural && pick.as_ref().is_some_and(|p| !in_chord(p)) {
            if let Some(alt) = interval
                .alternatives()
                .iter()
                .filter_map(|&s| diatonic_shift(n.pitch, s, key))
                .find(|p| fits(p) && in_chord(p))
            {
                pick = Some(alt);
                adjusted = true;
            }
        }
        // Fuera de registro: una octava más lejos de la melodía (sin cruzarla).
        if pick.is_none() {
            let further = if interval == VoiceInterval::ThirdAbove {
                7
            } else {
                -7
            };
            pick = diatonic_shift(n.pitch, interval.steps() + further, key).filter(&fits);
        }
        let Some(p) = pick else {
            report.skipped += 1;
            continue;
        };
        if adjusted {
            report.adjusted += 1;
        } else {
            report.parallel += 1;
        }
        if let Ok(mut v) = NoteEvent::new(n.start, n.duration, p) {
            v.id = Uuid::new_v4();
            v.velocity = n.velocity.saturating_sub(10).max(1);
            v.status = NoteStatus::Automatic;
            v.articulations = n.articulations.clone();
            v.staff = 0;
            out.push(v);
        }
    }
    (out, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use accordo_domain::{KeyChange, MeterMap, Mode, Tick, TimeSignature, instruments};

    fn key(f: i8, m: Mode) -> KeySignature {
        KeySignature::new(f, m).unwrap()
    }

    fn melody(notes: &[(u64, u64, Step, i8, i8)]) -> Vec<NoteEvent> {
        notes
            .iter()
            .map(|&(s, d, st, alt, o)| {
                NoteEvent::new(Tick(s), Tick(d), SpelledPitch::new(st, alt, o).unwrap()).unwrap()
            })
            .collect()
    }

    #[test]
    fn diatonic_thirds_follow_the_key() {
        let d = key(2, Mode::Major); // Re mayor
        let shift = |st, alt, o, s| {
            diatonic_shift(SpelledPitch::new(st, alt, o).unwrap(), s, d)
                .unwrap()
                .to_string()
        };
        assert_eq!(shift(Step::A, 0, 4, -2), "F#4");
        assert_eq!(shift(Step::D, 0, 5, -2), "B4");
        assert_eq!(shift(Step::E, 0, 5, -2), "C#5");
        assert_eq!(shift(Step::C, 1, 5, -5), "E4");
        assert_eq!(shift(Step::B, 0, 4, 2), "D5");
    }

    #[test]
    fn second_voice_in_thirds_adjusted_to_chords() {
        // Re mayor, acorde de Re en el compás: La-Si-Do♯ en negras y Re blanca.
        let mut keys = KeyMap::new(key(2, Mode::Major));
        keys.set(KeyChange {
            at: Tick(0),
            key: key(2, Mode::Major),
            confidence: None,
        });
        let m = melody(&[
            (0, 960, Step::A, 0, 4),
            (960, 480, Step::B, 0, 4),
            (1440, 480, Step::C, 1, 5),
            (1920, 1920, Step::D, 0, 5),
        ]);
        let chords = vec![harmony::chord_choice(
            key(2, Mode::Major),
            0,
            Tick(0),
            Tick(3840),
        )];
        let (v, r) = second_voice(&m, &keys, &chords, VoiceInterval::ThirdBelow, (55, 88));
        let got: Vec<String> = v.iter().map(|n| n.pitch.to_string()).collect();
        // La (negra, inicio del acorde): tercera Fa♯ (nota del acorde).
        // Si y Do♯ (corcheas): terceras de paso Sol y La.
        // Re (blanca): la tercera Si no está en Re mayor → sexta Fa♯ (del acorde).
        assert_eq!(got, ["F#4", "G4", "A4", "F#4"]);
        assert_eq!((r.parallel, r.adjusted, r.skipped), (3, 1, 0));
        assert!(
            v.iter()
                .zip(&m)
                .all(|(a, b)| a.start == b.start && a.duration == b.duration)
        );
    }

    #[test]
    fn range_and_sixths() {
        let keys = KeyMap::new(key(0, Mode::Major));
        let m = melody(&[(0, 480, Step::C, 0, 5), (480, 480, Step::G, 0, 3)]);
        // Sextas por debajo en un registro de violín: Do5 → Mi4; Sol3 no cabe por
        // debajo y no se sube por encima de la melodía.
        let (v, r) = second_voice(&m, &keys, &[], VoiceInterval::SixthBelow, (55, 100));
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].pitch.to_string(), "E4");
        assert_eq!(r.skipped, 1);
        let _ = (
            MeterMap::new(TimeSignature::new(4, 4).unwrap()),
            instruments::CATALOG.len(),
        );
    }
}
