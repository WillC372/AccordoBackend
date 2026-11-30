//! Comprueba en la melodía medida los rasgos melódicos que la descripción de
//! un ritmo menciona (ver [`crate::genres::MelodicTrait`]).
//!
//! Los umbrales son criterios explícitos, no aprendidos: se dicen en cada
//! explicación para que se puedan discutir y ajustar.

use accordo_analysis::melody::MelodyFeatures;
use accordo_domain::KeySignature;
use serde::Serialize;

use crate::genres::MelodicTrait;

const PCS: [&str; 12] = [
    "Do", "Do♯", "Re", "Mi♭", "Mi", "Fa", "Fa♯", "Sol", "La♭", "La", "Si♭", "Si",
];

/// Uso máximo de las dos notas «extra» para llamar pentatónica a una melodía.
pub const PENTATONIC_MAX_EXTRA: f64 = 0.12;
/// Uso mínimo de esas notas para llamarla diatónica.
pub const DIATONIC_MIN_EXTRA: f64 = 0.15;
/// Ámbito máximo (semitonos) de «una octava».
pub const OCTAVE: u8 = 12;
/// Proporción mínima de unísonos y segundas para que «predominen».
pub const STEPS_MIN: f64 = 0.6;
/// Diferencia máxima entre pasos que suben y que bajan en un contorno ondulado.
pub const UNDULATING_MAX_BIAS: f64 = 0.12;
/// Proporción mínima de frases que bajan para un contorno descendente.
pub const DESCENDING_MIN: f64 = 0.6;
/// Proporción mínima de notas con tercera simultánea.
pub const THIRDS_MIN: f64 = 0.15;
/// Proporción mínima de figuras repetidas del acompañamiento.
pub const OSTINATO_MIN: f64 = 0.15;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitCheck {
    pub r#trait: MelodicTrait,
    pub ok: bool,
    pub explanation: String,
}

fn pct(x: f64) -> String {
    format!("{} %", (x * 100.0).round() as i32)
}

pub fn check(
    t: MelodicTrait,
    f: &MelodyFeatures,
    key: Option<&KeySignature>,
) -> Option<TraitCheck> {
    let extra = format!(
        "{} y {}",
        PCS[f.extra_pcs[0] as usize], PCS[f.extra_pcs[1] as usize]
    );
    let (ok, explanation) = match t {
        MelodicTrait::Pentatonic => (
            f.extra_degrees <= PENTATONIC_MAX_EXTRA,
            format!(
                "Escala pentatónica: las dos notas que le faltan a la pentatónica ({extra}) ocupan el {} del tiempo (hasta {} cuenta como pentatónica).",
                pct(f.extra_degrees),
                pct(PENTATONIC_MAX_EXTRA)
            ),
        ),
        MelodicTrait::Diatonic => (
            f.extra_degrees >= DIATONIC_MIN_EXTRA,
            format!(
                "Escala diatónica: las notas {extra}, que la pentatónica no tiene, ocupan el {} del tiempo (desde {} cuenta como diatónica).",
                pct(f.extra_degrees),
                pct(DIATONIC_MIN_EXTRA)
            ),
        ),
        MelodicTrait::NarrowRange => (
            f.range_semitones <= OCTAVE,
            format!(
                "Ámbito de una octava: la melodía abarca {} semitonos (sin contar los extremos raros).",
                f.range_semitones
            ),
        ),
        MelodicTrait::StepsAndUnisons => (
            f.intervals[0] + f.intervals[1] >= STEPS_MIN,
            format!(
                "Unísonos y segundas: son el {} de los movimientos (desde {} predominan).",
                pct(f.intervals[0] + f.intervals[1]),
                pct(STEPS_MIN)
            ),
        ),
        MelodicTrait::Undulating => (
            (f.steps_up - f.steps_down).abs() <= UNDULATING_MAX_BIAS
                && f.descending_phrases < DESCENDING_MIN,
            format!(
                "Contorno ondulado: sube el {} y baja el {} de las veces; el {} de las frases termina más abajo.",
                pct(f.steps_up),
                pct(f.steps_down),
                pct(f.descending_phrases)
            ),
        ),
        MelodicTrait::Descending => (
            f.descending_phrases >= DESCENDING_MIN,
            format!(
                "Línea descendente: el {} de las frases termina más abajo de donde empieza (desde {}).",
                pct(f.descending_phrases),
                pct(DESCENDING_MIN)
            ),
        ),
        MelodicTrait::ParallelThirds => (
            f.parallel_thirds >= THIRDS_MIN,
            format!(
                "Terceras paralelas: el {} de las notas de la melodía suena con otra a una tercera o sexta (desde {}).",
                pct(f.parallel_thirds),
                pct(THIRDS_MIN)
            ),
        ),
        MelodicTrait::Ostinato => (
            f.ostinato >= OSTINATO_MIN,
            format!(
                "Ostinato: el {} de las figuras del acompañamiento se repite al menos 4 veces (desde {}).",
                pct(f.ostinato),
                pct(OSTINATO_MIN)
            ),
        ),
        MelodicTrait::MinorKey => {
            let k = key?;
            (
                k.mode.is_minor_type(),
                format!(
                    "Tonalidad menor: la tonalidad detectada es {}.",
                    k.name_es()
                ),
            )
        }
    };
    Some(TraitCheck {
        r#trait: t,
        ok,
        explanation: format!("{} {}", if ok { "✓" } else { "✗" }, explanation),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use accordo_domain::Mode;

    fn features() -> MelodyFeatures {
        MelodyFeatures {
            notes: 100,
            diatonic_fit: 0.95,
            pentatonic_fit: 0.93,
            extra_degrees: 0.02,
            extra_pcs: [5, 11],
            range_semitones: 17,
            intervals: [0.2, 0.3, 0.3, 0.2],
            descending_phrases: 0.7,
            steps_up: 0.3,
            steps_down: 0.5,
            parallel_thirds: 0.3,
            ostinato: 0.4,
            notes_per_second: 3.0,
        }
    }

    #[test]
    fn checks_traits_against_measurements() {
        let f = features();
        let c = |t| check(t, &f, None).unwrap();
        assert!(c(MelodicTrait::Pentatonic).ok);
        assert!(c(MelodicTrait::Pentatonic).explanation.contains("Fa y Si"));
        assert!(!c(MelodicTrait::Diatonic).ok);
        assert!(!c(MelodicTrait::NarrowRange).ok);
        assert!(!c(MelodicTrait::StepsAndUnisons).ok);
        assert!(!c(MelodicTrait::Undulating).ok);
        assert!(c(MelodicTrait::Descending).ok);
        assert!(c(MelodicTrait::ParallelThirds).ok);
        assert!(c(MelodicTrait::Ostinato).ok);
        assert!(check(MelodicTrait::MinorKey, &f, None).is_none());
        let k = KeySignature::new(1, Mode::Minor).unwrap();
        let m = check(MelodicTrait::MinorKey, &f, Some(&k)).unwrap();
        assert!(m.ok && m.explanation.contains("Mi menor"));
    }
}
