//! Rasgos de la melodía de una grabación, medidos sobre notas transcritas:
//! escala (pentatónica o diatónica), ámbito, intervalos, contorno, terceras
//! paralelas y ostinatos del acompañamiento.
//!
//! Son mediciones, no juicios: cada rasgo se devuelve con su valor para que
//! la explicación diga qué se midió. La transcripción automática tiene
//! errores (notas sueltas de armónicos, voces que se cruzan); por eso se
//! descartan las notas muy cortas o débiles y se usan proporciones.

use serde::Serialize;

/// Nota transcrita: inicio (s), fin (s), altura MIDI, intensidad (0..1).
pub type Note = (f64, f64, u8, f32);

/// Escala mayor (y sus modos, p. ej. la menor natural) desde la tónica.
const DIATONIC: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Pentatónica mayor (sus modos incluyen la pentatónica menor).
const PENTATONIC: [usize; 5] = [0, 2, 4, 7, 9];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MelodyFeatures {
    /// Notas de melodía analizadas.
    pub notes: usize,
    /// Fracción del tiempo de melodía que cabe en la mejor escala de 7 notas.
    pub diatonic_fit: f64,
    /// Fracción que cabe en la mejor pentatónica.
    pub pentatonic_fit: f64,
    /// Uso de las dos notas de la escala de 7 que la pentatónica no tiene
    /// (fracción del tiempo dentro de la escala de 7).
    pub extra_degrees: f64,
    /// Clases de altura de esas dos notas (0 = Do).
    pub extra_pcs: [u8; 2],
    /// Ámbito en semitonos entre los percentiles 5 y 95.
    pub range_semitones: u8,
    /// Proporción de intervalos de unísono, de segunda (1–2 semitonos), de
    /// tercera (3–4) y mayores.
    pub intervals: [f64; 4],
    /// Proporción de frases que terminan más abajo de donde empiezan.
    pub descending_phrases: f64,
    /// Pasos ascendentes y descendentes (fracción de los movimientos).
    pub steps_up: f64,
    pub steps_down: f64,
    /// Fracción de notas de melodía con otra nota simultánea a una tercera
    /// (o una sexta) de distancia.
    pub parallel_thirds: f64,
    /// Fracción de figuras de 4 notas del acompañamiento que se repiten al
    /// menos 4 veces (ostinato).
    pub ostinato: f64,
    /// Notas por segundo de la melodía (lo «pausado»).
    pub notes_per_second: f64,
}

/// Línea melódica: las notas más fuertes y largas, sin solapes (si dos se
/// solapan, queda la de mayor intensidad). La transcripción automática
/// confunde a veces la octava (toma un armónico): una nota a 9 semitonos o
/// más de la mediana de sus vecinas se mueve de octava hacia ellas.
pub fn melody_line(notes: &[Note]) -> Vec<Note> {
    let mut out = raw_line(notes);
    let pitches: Vec<i32> = out.iter().map(|n| n.2 as i32).collect();
    for (i, n) in out.iter_mut().enumerate() {
        let a = i.saturating_sub(5);
        let b = (i + 6).min(pitches.len());
        let mut near: Vec<i32> = pitches[a..b].to_vec();
        near.sort_unstable();
        let med = near[near.len() / 2];
        let mut p = n.2 as i32;
        while p - med >= 9 {
            p -= 12;
        }
        while med - p >= 9 {
            p += 12;
        }
        n.2 = p.clamp(0, 127) as u8;
    }
    out
}

fn raw_line(notes: &[Note]) -> Vec<Note> {
    let mut v: Vec<Note> = notes
        .iter()
        .copied()
        .filter(|n| n.1 - n.0 >= 0.08 && n.3 >= 0.35)
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Note> = Vec::new();
    for n in v {
        match out.last_mut() {
            Some(last) if n.0 < last.1 - 0.03 => {
                if n.3 > last.3 {
                    *last = n;
                }
            }
            _ => out.push(n),
        }
    }
    out
}

fn best_fit(hist: &[f64; 12], scale: &[usize]) -> (f64, usize) {
    let total: f64 = hist.iter().sum();
    (0..12)
        .map(|t| {
            (
                scale.iter().map(|d| hist[(t + d) % 12]).sum::<f64>() / total,
                t,
            )
        })
        .fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a })
}

/// Mide los rasgos. `melody`: notas de la voz o el instrumento líder;
/// `accompaniment`: notas del resto (para terceras y ostinatos).
pub fn melody_features(melody: &[Note], accompaniment: &[Note]) -> Option<MelodyFeatures> {
    let line = melody_line(melody);
    if line.len() < 16 {
        return None;
    }
    let mut hist = [0.0f64; 12];
    for n in &line {
        hist[(n.2 % 12) as usize] += n.1 - n.0;
    }
    let (diatonic_fit, tonic) = best_fit(&hist, &DIATONIC);
    // Mejor pentatónica dentro de esa escala de 7 (quita dos notas).
    let mut pent = (0.0, [0u8; 2]);
    for t in 0..12 {
        let set: Vec<usize> = PENTATONIC.iter().map(|d| (t + d) % 12).collect();
        let inside = set
            .iter()
            .all(|pc| DIATONIC.iter().any(|d| (tonic + d) % 12 == *pc));
        if !inside {
            continue;
        }
        let fit = set.iter().map(|&pc| hist[pc]).sum::<f64>() / hist.iter().sum::<f64>();
        if fit > pent.0 {
            let extra: Vec<u8> = DIATONIC
                .iter()
                .map(|d| ((tonic + d) % 12) as u8)
                .filter(|pc| !set.contains(&(*pc as usize)))
                .collect();
            pent = (fit, [extra[0], extra[1]]);
        }
    }
    let extra_degrees = if diatonic_fit > 0.0 {
        (diatonic_fit - pent.0) / diatonic_fit
    } else {
        0.0
    };
    let mut pitches: Vec<u8> = line.iter().map(|n| n.2).collect();
    pitches.sort_unstable();
    let pct = |p: f64| pitches[((pitches.len() - 1) as f64 * p).round() as usize];
    let range_semitones = pct(0.95) - pct(0.05);
    // Intervalos y frases (una pausa de más de 0,4 s separa frases).
    let mut iv = [0usize; 4];
    let (mut up, mut down, mut moves) = (0usize, 0usize, 0usize);
    let mut phrases = Vec::new();
    let mut start = 0;
    for i in 1..line.len() {
        if line[i].0 - line[i - 1].1 > 0.4 {
            phrases.push((start, i - 1));
            start = i;
            continue;
        }
        let d = line[i].2 as i32 - line[i - 1].2 as i32;
        let a = d.unsigned_abs();
        iv[match a {
            0 => 0,
            1 | 2 => 1,
            3 | 4 => 2,
            _ => 3,
        }] += 1;
        moves += 1;
        if d > 0 {
            up += 1;
        } else if d < 0 {
            down += 1;
        }
    }
    phrases.push((start, line.len() - 1));
    let long: Vec<&(usize, usize)> = phrases.iter().filter(|(a, b)| b - a >= 3).collect();
    let descending = long
        .iter()
        .filter(|(a, b)| (line[*b].2 as i32) < line[*a].2 as i32)
        .count() as f64
        / long.len().max(1) as f64;
    let nm = moves.max(1) as f64;
    // Terceras (o sextas) simultáneas en el acompañamiento o en otra voz.
    let others: Vec<&Note> = accompaniment
        .iter()
        .chain(melody.iter())
        .filter(|n| n.3 >= 0.3)
        .collect();
    let thirds = line
        .iter()
        .filter(|m| {
            others.iter().any(|o| {
                (o.0 - m.0).abs() < 0.06 && {
                    let d = (o.2 as i32 - m.2 as i32).unsigned_abs();
                    matches!(d, 3 | 4 | 8 | 9)
                }
            })
        })
        .count() as f64
        / line.len() as f64;
    // Ostinato: figuras de 4 intervalos (independientes de la transposición)
    // en la línea más alta del acompañamiento.
    let acc = melody_line(accompaniment);
    let ostinato = if acc.len() >= 12 {
        let ints: Vec<i32> = acc
            .windows(2)
            .map(|w| w[1].2 as i32 - w[0].2 as i32)
            .collect();
        let mut counts = std::collections::HashMap::new();
        for g in ints.windows(4) {
            *counts.entry(g.to_vec()).or_insert(0usize) += 1;
        }
        let grams = ints.len().saturating_sub(3).max(1);
        counts.values().filter(|c| **c >= 4).sum::<usize>() as f64 / grams as f64
    } else {
        0.0
    };
    let span = line.last().unwrap().1 - line[0].0;
    Some(MelodyFeatures {
        notes: line.len(),
        diatonic_fit,
        pentatonic_fit: pent.0,
        extra_degrees,
        extra_pcs: pent.1,
        range_semitones,
        intervals: iv.map(|c| c as f64 / nm),
        descending_phrases: descending,
        steps_up: up as f64 / nm,
        steps_down: down as f64 / nm,
        parallel_thirds: thirds,
        ostinato,
        notes_per_second: line.len() as f64 / span.max(1.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(pitches: &[u8], dur: f64, gap_every: usize) -> Vec<Note> {
        let mut t = 0.0;
        let mut out = Vec::new();
        for (i, &p) in pitches.iter().enumerate() {
            out.push((t, t + dur * 0.9, p, 0.8));
            t += dur;
            if gap_every > 0 && (i + 1) % gap_every == 0 {
                t += 0.6;
            }
        }
        out
    }

    #[test]
    fn pentatonic_descending_with_thirds_and_ostinato() {
        // Melodía pentatónica (La menor: La Do Re Mi Sol) en frases que bajan,
        // con una segunda voz a una tercera y un ostinato de guitarra.
        let phrase = [76u8, 74, 72, 69, 67, 69, 64, 62];
        let pitches: Vec<u8> = phrase.iter().cycle().take(64).copied().collect();
        let mel = notes(&pitches, 0.3, 8);
        let mut acc: Vec<Note> = mel.iter().map(|n| (n.0, n.1, n.2 - 3, 0.7)).collect();
        let fig = [57u8, 60, 64, 60, 57, 55];
        acc.extend(
            notes(
                &fig.iter().cycle().take(60).copied().collect::<Vec<_>>(),
                0.15,
                0,
            )
            .iter()
            .map(|n| (n.0 + 0.07, n.1, n.2, n.3)),
        );
        let f = melody_features(&mel, &acc).unwrap();
        assert!(f.pentatonic_fit > 0.99, "{f:?}");
        assert!(f.extra_degrees < 0.01);
        assert!(f.descending_phrases > 0.9, "{f:?}");
        assert!(f.parallel_thirds > 0.9, "{f:?}");
        assert!(f.ostinato > 0.5, "{f:?}");
    }

    #[test]
    fn diatonic_narrow_undulating_with_seconds() {
        // Melodía diatónica (Do mayor, con Fa), ámbito de una quinta, casi
        // todo por grados conjuntos y repeticiones; sube y baja lo mismo.
        let phrase = [
            60u8, 62, 64, 64, 65, 64, 62, 62, 64, 65, 67, 65, 64, 62, 60, 60,
        ];
        let pitches: Vec<u8> = phrase.iter().cycle().take(64).copied().collect();
        let f = melody_features(&notes(&pitches, 0.5, 16), &[]).unwrap();
        assert!(f.diatonic_fit > 0.99);
        assert!(f.extra_degrees > 0.15, "{f:?}");
        assert!(f.range_semitones <= 12, "{f:?}");
        assert!(f.intervals[0] + f.intervals[1] > 0.8, "{f:?}");
        assert!((f.steps_up - f.steps_down).abs() < 0.2, "{f:?}");
        assert_eq!(f.parallel_thirds, 0.0);
    }

    #[test]
    fn octave_errors_are_folded_back() {
        // Melodía de una sexta con algunas notas transcritas una octava arriba
        // o abajo: el ámbito medido sigue siendo una sexta.
        let mut pitches: Vec<u8> = [60u8, 62, 64, 65, 67, 69, 67, 65, 64, 62]
            .iter()
            .cycle()
            .take(60)
            .copied()
            .collect();
        for i in [7usize, 19, 33, 48] {
            pitches[i] += 12;
        }
        pitches[25] -= 12;
        let f = melody_features(&notes(&pitches, 0.3, 10), &[]).unwrap();
        assert_eq!(f.range_semitones, 9, "{f:?}");
    }

    #[test]
    fn too_few_notes() {
        assert!(melody_features(&notes(&[60, 62, 64], 0.3, 0), &[]).is_none());
    }
}
