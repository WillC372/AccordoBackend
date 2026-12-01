//! Informe de tonalidad de una grabación con su explicación.
//!
//! Combina tres indicios independientes: el cromagrama del audio (con la
//! afinación compensada), el perfil de las notas transcritas y la nota en que
//! reposa el bajo al final. Entre tonalidades relativas (p. ej. Mi menor y
//! Sol mayor, que usan las mismas notas) el cromagrama casi no distingue: lo
//! que decide es la nota de reposo, y si no hay indicio claro se dice.

use accordo_domain::{KeySignature, Step};
use serde::Serialize;

use crate::{KeyCandidate, estimate_key};

const PCS: [&str; 12] = [
    "Do", "Do♯", "Re", "Mi♭", "Mi", "Fa", "Fa♯", "Sol", "La♭", "La", "Si♭", "Si",
];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyReport {
    pub key: KeySignature,
    pub name: String,
    /// «alta», «media» o «baja».
    pub confidence: String,
    /// Siguientes candidatas (nombre y correlación).
    pub alternatives: Vec<(String, f64)>,
    pub tuning_cents: f64,
    pub explanation: Vec<String>,
}

/// Clase de altura (0 = Do) de la tónica.
pub fn tonic_pc(k: &KeySignature) -> u8 {
    let (step, alter) = k.tonic();
    let base = match step {
        Step::C => 0,
        Step::D => 2,
        Step::E => 4,
        Step::F => 5,
        Step::G => 7,
        Step::A => 9,
        Step::B => 11,
    };
    (base + alter as i32).rem_euclid(12) as u8
}

/// Mismo modo y armaduras vecinas (p. ej. Re menor y La menor).
fn fifth_apart(a: &KeySignature, b: &KeySignature) -> bool {
    a.mode == b.mode && (a.fifths - b.fifths).abs() == 1
}

fn relative(a: &KeySignature, b: &KeySignature) -> bool {
    a.fifths == b.fifths && a.mode != b.mode
}

/// `chroma`: perfil del audio ya compensado; `tuning_cents`: desvío medido;
/// `notes`: perfil de las notas transcritas (si hay); `final_bass`: clase de
/// altura en que reposa el bajo al final (si se pudo medir).
pub fn key_report(
    chroma: &[f64; 12],
    tuning_cents: f64,
    notes: Option<&[f64; 12]>,
    final_bass: Option<u8>,
) -> Option<KeyReport> {
    // Dos indicios independientes: si hay notas transcritas, cada tonalidad
    // se puntúa con el promedio de su parecido con el audio y con las notas.
    let audio = estimate_key(chroma);
    let by_notes = notes.map(estimate_key).unwrap_or_default();
    let mut cands: Vec<KeyCandidate> = audio
        .iter()
        .map(|a| {
            let n = by_notes.iter().find(|n| n.key == a.key);
            KeyCandidate {
                key: a.key,
                correlation: n.map_or(a.correlation, |n| 0.5 * (a.correlation + n.correlation)),
                confidence: 0.0,
            }
        })
        .collect();
    cands.sort_by(|a, b| b.correlation.total_cmp(&a.correlation));
    let first = cands.first()?.clone();
    let mut chosen: KeyCandidate = first.clone();
    let mut lines = Vec::new();
    // Rivales casi empatados que se confunden a menudo: relativas (mismas
    // notas) o a una quinta (tónica y dominante). Decide la nota de reposo
    // del bajo al final.
    let rival = cands
        .iter()
        .skip(1)
        .take(3)
        .find(|c| {
            first.correlation - c.correlation < 0.08
                && (relative(&c.key, &first.key) || fifth_apart(&c.key, &first.key))
        })
        .cloned();
    if let Some(r) = &rival {
        let why = if relative(&r.key, &first.key) {
            "usan las mismas notas"
        } else {
            "están a una quinta (la tónica y la dominante se confunden)"
        };
        let (a, b) = (first.key.name_es(), r.key.name_es());
        match final_bass {
            Some(pc) if pc == tonic_pc(&r.key) => {
                lines.push(format!(
                    "{a} y {b} {why} y quedan casi empatadas; el bajo termina en {}, la tónica de {b}: se elige {b}.",
                    PCS[pc as usize]
                ));
                chosen = r.clone();
            }
            Some(pc) if pc == tonic_pc(&first.key) => lines.push(format!(
                "{a} y {b} {why} y quedan casi empatadas; el bajo termina en {}, la tónica de {a}.",
                PCS[pc as usize]
            )),
            _ => lines.push(format!(
                "{a} y {b} {why} y quedan casi empatadas; el final no deja clara la nota de reposo, así que podría ser cualquiera de las dos."
            )),
        }
    }
    let margin = cands
        .iter()
        .find(|c| c.key != chosen.key && !relative(&c.key, &chosen.key))
        .map_or(1.0, |c| chosen.correlation - c.correlation);
    let confidence = if chosen.correlation >= 0.7 && margin >= 0.08 {
        "alta"
    } else if chosen.correlation >= 0.5 {
        "media"
    } else {
        "baja"
    };
    let corr = |list: &[KeyCandidate]| {
        list.iter()
            .find(|c| c.key == chosen.key)
            .map_or(0.0, |c| c.correlation)
    };
    let mut explanation = vec![if by_notes.is_empty() {
        format!(
            "Tonalidad: {} (confianza {confidence}; parecido del audio con su perfil {:.0} %).",
            chosen.key.name_es(),
            corr(&audio) * 100.0
        )
    } else {
        format!(
            "Tonalidad: {} (confianza {confidence}; parecido con su perfil: audio {:.0} %, notas transcritas {:.0} %).",
            chosen.key.name_es(),
            corr(&audio) * 100.0,
            corr(&by_notes) * 100.0
        )
    }];
    let total: f64 = chroma.iter().sum();
    let mut order: Vec<usize> = (0..12).collect();
    order.sort_by(|a, b| chroma[*b].total_cmp(&chroma[*a]));
    explanation.push(format!(
        "Notas más presentes: {}.",
        order
            .iter()
            .take(7)
            .map(|&i| format!("{} {:.0} %", PCS[i], 100.0 * chroma[i] / total))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    if tuning_cents.abs() >= 10.0 {
        explanation.push(format!(
            "La grabación está afinada {tuning_cents:+.0} cents respecto a La = 440 Hz; se compensó antes de calcular."
        ));
    }
    explanation.extend(lines);
    // Qué dice cada indicio por separado.
    if let (Some(a), Some(n)) = (audio.first(), by_notes.first()) {
        explanation.push(if a.key == n.key {
            format!(
                "El audio y las notas transcritas coinciden por separado en {}.",
                a.key.name_es()
            )
        } else if relative(&a.key, &n.key) {
            format!(
                "Por separado, el audio da {} y las notas {}: son relativas (mismas notas, otra tónica).",
                a.key.name_es(),
                n.key.name_es()
            )
        } else {
            format!(
                "Por separado, el audio da {} y las notas {}: no coinciden, tómalo con cautela.",
                a.key.name_es(),
                n.key.name_es()
            )
        });
    }
    explanation.push(
        "Si la canción cambia de tonalidad, esta es la que predomina en lo analizado.".into(),
    );
    let alternatives = cands
        .iter()
        .filter(|c| c.key != chosen.key)
        .take(2)
        .map(|c| (c.key.name_es(), c.correlation))
        .collect();
    Some(KeyReport {
        key: chosen.key,
        name: chosen.key.name_es(),
        confidence: confidence.into(),
        alternatives,
        tuning_cents,
        explanation,
    })
}

/// Clase de altura en que reposa el bajo en los últimos `seconds` segundos
/// (la más sostenida), si hay notas.
pub fn final_bass_pc(bass: &[(f64, f64, u8)], seconds: f64) -> Option<u8> {
    let end = bass.iter().map(|n| n.1).fold(0.0, f64::max);
    let mut w = [0.0f64; 12];
    for &(s, e, m) in bass.iter().filter(|n| n.1 > end - seconds) {
        w[(m % 12) as usize] += e - s.max(end - seconds);
    }
    let (i, v) = w.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    (*v > 0.0).then_some(i as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use accordo_domain::Mode;

    /// Perfil de escala menor natural de Mi (Mi Fa♯ Sol La Si Do Re) con peso
    /// en tónica, tercera y quinta.
    fn e_minor() -> [f64; 12] {
        let mut p = [0.2; 12];
        for (pc, w) in [
            (4, 6.0),
            (6, 2.0),
            (7, 4.0),
            (9, 3.0),
            (11, 5.0),
            (0, 2.5),
            (2, 3.0),
        ] {
            p[pc] = w;
        }
        p
    }

    #[test]
    fn reports_key_with_explanation() {
        let r = key_report(&e_minor(), 18.0, Some(&e_minor()), Some(4)).unwrap();
        assert_eq!(r.key, KeySignature::new(1, Mode::Minor).unwrap());
        assert_eq!(r.name, "Mi menor");
        let text = r.explanation.join("\n");
        assert!(text.contains("+18 cents"), "{text}");
        assert!(
            text.contains("coinciden por separado en Mi menor"),
            "{text}"
        );
        assert!(text.contains("Notas más presentes: Mi"), "{text}");
    }

    #[test]
    fn relative_keys_are_decided_by_the_final_bass_note() {
        // Perfil plano de la escala (sin peso de tónica): Mi menor y Sol mayor empatan.
        let mut p = [0.1; 12];
        for pc in [4, 6, 7, 9, 11, 0, 2] {
            p[pc] = 3.0;
        }
        p[7] = 3.3;
        p[4] = 3.25;
        let sol = key_report(&p, 0.0, None, Some(7)).unwrap();
        let mi = key_report(&p, 0.0, None, Some(4)).unwrap();
        assert_eq!(sol.name, "Sol mayor", "{:?}", sol.explanation);
        assert_eq!(mi.name, "Mi menor", "{:?}", mi.explanation);
        assert!(
            mi.explanation
                .iter()
                .any(|l| l.contains("el bajo termina en Mi"))
        );
        let none = key_report(&p, 0.0, None, None).unwrap();
        assert!(
            none.explanation
                .iter()
                .any(|l| l.contains("podría ser cualquiera"))
        );
    }

    #[test]
    fn keys_a_fifth_apart_are_decided_by_the_final_bass_note() {
        // Notas de Re menor y Sol menor mezcladas: casi empate.
        let mut p = [0.2; 12];
        for (pc, w) in [
            (2, 5.0),
            (7, 5.0),
            (9, 3.5),
            (10, 3.5),
            (5, 3.0),
            (0, 2.5),
            (4, 1.5),
            (3, 1.5),
        ] {
            p[pc] = w;
        }
        let re = key_report(&p, 0.0, None, Some(2)).unwrap();
        let sol = key_report(&p, 0.0, None, Some(7)).unwrap();
        assert_eq!(re.name, "Re menor", "{:?}", re.explanation);
        assert_eq!(sol.name, "Sol menor", "{:?}", sol.explanation);
        assert!(re.explanation.iter().any(|l| l.contains("a una quinta")));
    }

    #[test]
    fn final_bass() {
        let bass = [(0.0, 50.0, 40u8), (55.0, 58.0, 43), (58.0, 66.0, 40)];
        assert_eq!(final_bass_pc(&bass, 10.0), Some(4));
        assert_eq!(final_bass_pc(&[], 10.0), None);
        assert_eq!(tonic_pc(&KeySignature::new(-2, Mode::Major).unwrap()), 10);
    }
}
