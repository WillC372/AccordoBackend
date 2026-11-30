//! Aprender el ritmo de una grabación sin alinearla a mano.
//!
//! [`crate::learn`] necesita que el tempo y el compás del proyecto coincidan
//! con la canción y que el clip empiece en una barra. Aquí no: la grabación se
//! recorre en tramos y en cada uno se busca el tempo y la fase. Con una
//! plantilla de referencia del mismo compás (por ejemplo, el borrador del
//! ritmo), se busca además el compás de arranque que mejor la ajusta; sin
//! ella, el tempo con el que los golpes se repiten más constantes de ciclo a
//! ciclo y, como primer pulso, el paso con los ataques más fuertes.
//!
//! Luego cada ataque se ubica en su ciclo y su paso, y se conserva el golpe
//! de un paso si aparece en al menos `threshold` de los ciclos analizados.
//! La referencia solo orienta la alineación: los golpes salen de la
//! grabación, coincidan o no con ella. Para el bajo, si hay notas
//! transcritas, el grado se calcula respecto al acorde estimado de cada
//! ciclo con las notas del resto.

use accordo_domain::TimeSignature;
use serde::Serialize;

use crate::identify::{
    AudioLayers, Fit, Grid, TOLERANCE, centered, consistent_rotations, fit_window, grid, template,
    timing, track_beats, windows,
};
use crate::learn::{DRUM_BANDS, TimedNote, chord_root};
use crate::{BassDegree, BassHit, ChordHit, DrumHit, RhythmPattern};

pub struct AutoLearnOptions<'a> {
    pub name: &'a str,
    pub genre: &'a str,
    pub source: Option<String>,
    pub meter: TimeSignature,
    /// Compases de la plantilla (1..=4).
    pub bars: u8,
    /// Plantilla que orienta la alineación (se usa si tiene el mismo compás y
    /// número de compases).
    pub reference: Option<&'a RhythmPattern>,
    /// Fracción mínima de ciclos en que debe aparecer un golpe.
    pub threshold: f32,
    /// Rango de tempo en negras por minuto (si se conoce).
    pub tempo: Option<(f64, f64)>,
}

/// Notas transcritas para estimar el grado del bajo.
pub struct Notes<'a> {
    pub bass: &'a [TimedNote],
    pub other: &'a [TimedNote],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLearnReport {
    /// Pulsos por minuto (mediana de los tramos).
    pub pulse_bpm: f32,
    /// Fracción de ataques que cae en la rejilla.
    pub coverage: f32,
    /// Ciclos de la plantilla analizados.
    pub cycles: usize,
    pub windows: usize,
    /// Si la alineación usó la plantilla de referencia.
    pub used_reference: bool,
    /// Proporción media de ciclos en que aparecen los golpes conservados, por
    /// capa (bombo, caja, platillos, bajo, acorde); 0 si la capa queda vacía.
    pub consistency: [f32; 5],
    /// Calidad media del ajuste en los tramos (0..1).
    pub fit: f32,
}

/// Rango de pulsos por defecto sin plantilla.
const FREE_RANGE: (f64, f64) = (50.0, 200.0);

pub fn autolearn(
    audio: &AudioLayers,
    notes: Option<Notes>,
    opts: &AutoLearnOptions,
) -> (RhythmPattern, AutoLearnReport) {
    let mut pattern = RhythmPattern::new(opts.name, opts.genre, opts.meter, opts.bars.clamp(1, 4));
    pattern.source = opts.source.clone();
    let g = grid(&pattern);
    let all = crate::identify::all_layers(audio);
    let active: [bool; 5] =
        std::array::from_fn(|l| all[l].len() as f64 >= 0.5 * audio.seconds.max(1.0));
    let reference = opts
        .reference
        .filter(|r| r.meter == opts.meter && r.bars == pattern.bars);
    let tmpl = reference.map(|r| {
        let tv = template(r, &g);
        std::array::from_fn::<_, 5, _>(|l| centered(&tv[l]))
    });
    let compared: [bool; 5] = std::array::from_fn(|l| {
        active[l] || reference.is_some_and(|r| template(r, &g)[l].iter().any(|x| *x > 0.0))
    });
    let per_quarter = g.beat_ticks as f64 / 960.0;
    let range = match opts.tempo {
        Some((lo, hi)) => (lo * 0.92 / per_quarter, hi * 1.08 / per_quarter),
        None if tmpl.is_some() => (40.0, 240.0),
        None => FREE_RANGE,
    };
    let wins = windows(audio);
    let beats = track_beats(audio);
    let fitted: Vec<(usize, Fit)> = wins
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            fit_window(
                &w.onsets,
                w.start,
                w.len,
                &g,
                tmpl.as_ref(),
                &compared,
                &timing(&beats, range),
            )
            .map(|f| (i, f))
        })
        .collect();
    let fits: Vec<Fit> = fitted.iter().map(|(_, f)| f.clone()).collect();
    let rot = consistent_rotations(&fits, &compared);

    let steps = g.steps;
    let mut hits = vec![vec![0usize; steps]; 5];
    let mut strength = vec![vec![0.0f32; steps]; 5];
    let mut cycles = 0usize;
    // Grados del bajo observados por paso.
    let mut degrees: Vec<[usize; 3]> = vec![[0; 3]; steps];
    for ((wi, f), &r) in fitted.iter().zip(&rot) {
        let w = &wins[*wi];
        let span = |c: i64| -> Option<(f64, f64)> {
            let k = (c * steps as i64 + r as i64) as f64;
            Some((f.map.time(k)?, f.map.time(k + steps as f64)?))
        };
        // Ciclos completos dentro del tramo.
        let (Some(p0), Some(p1)) = (f.map.pos(0.0), f.map.pos(w.len)) else {
            continue;
        };
        let tol = TOLERANCE;
        let first = ((p0 - tol - r as f64) / steps as f64).ceil() as i64;
        let last = ((p1 + tol - r as f64) / steps as f64).floor() as i64 - 1;
        let full: Vec<i64> = (first..=last).collect();
        cycles += full.len();
        let place = |t: f64| -> Option<(i64, usize)> {
            let x = f.map.pos(t)?;
            let k = x.round();
            if (x - k).abs() > tol {
                return None;
            }
            let jj = k as i64 - r as i64;
            let c = jj.div_euclid(steps as i64);
            full.contains(&c)
                .then_some((c, jj.rem_euclid(steps as i64) as usize))
        };
        for l in 0..5 {
            let mut seen = std::collections::HashSet::new();
            for &(t, s) in &w.onsets[l] {
                if let Some((c, j)) = place(t) {
                    if seen.insert((c, j)) {
                        hits[l][j] += 1;
                        strength[l][j] += s;
                    }
                }
            }
        }
        if let Some(n) = &notes {
            for &c in &full {
                let Some((a, b)) = span(c) else { continue };
                let (a, b) = (a + w.start, b + w.start);
                let mut chord_notes: Vec<TimedNote> = n.other.to_vec();
                chord_notes.extend_from_slice(n.bass);
                let Some((root, _)) = chord_root(&chord_notes, a, b) else {
                    continue;
                };
                for &(s, _, m) in n.bass.iter().filter(|(s, _, _)| *s >= a - 0.05 && *s < b) {
                    if let Some((cc, j)) = place(s - w.start) {
                        if cc == c {
                            match (m as i32 - root as i32).rem_euclid(12) {
                                0 => degrees[j][0] += 1,
                                3 | 4 => degrees[j][1] += 1,
                                7 => degrees[j][2] += 1,
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }

    let mut consistency = [0.0f32; 5];
    if cycles > 0 {
        let at = |j: usize| (j as u64 * g.step_ticks) as u32;
        let total = (steps as u64 * g.step_ticks) as u32;
        let mut kept: [Vec<(usize, f32, u8)>; 5] = Default::default();
        for l in 0..5 {
            for j in 0..steps {
                let frac = hits[l][j] as f32 / cycles as f32;
                if hits[l][j] > 0 && frac >= opts.threshold {
                    let vel = 50.0 + 70.0 * strength[l][j] / hits[l][j] as f32;
                    kept[l].push((j, frac.min(1.0), vel.round().clamp(1.0, 127.0) as u8));
                }
            }
            if !kept[l].is_empty() {
                consistency[l] = kept[l].iter().map(|k| k.1).sum::<f32>() / kept[l].len() as f32;
            }
        }
        for (band, &(_, _, key)) in DRUM_BANDS.iter().enumerate() {
            for &(j, _, velocity) in &kept[band] {
                pattern.percussion.push(DrumHit {
                    at: at(j),
                    dur: g.step_ticks as u32,
                    key,
                    velocity,
                });
            }
        }
        let until =
            |list: &[(usize, f32, u8)], i: usize| list.get(i + 1).map_or(total, |n| at(n.0));
        for (i, &(j, _, velocity)) in kept[3].iter().enumerate() {
            let d = degrees[j];
            let degree = if d[1] > d[0] && d[1] >= d[2] {
                BassDegree::Third
            } else if d[2] > d[0] && d[2] > d[1] {
                BassDegree::Fifth
            } else {
                BassDegree::Root
            };
            pattern.bass.push(BassHit {
                at: at(j),
                dur: until(&kept[3], i) - at(j),
                degree,
                velocity,
            });
        }
        for (i, &(j, _, velocity)) in kept[4].iter().enumerate() {
            pattern.harmony.push(ChordHit {
                at: at(j),
                dur: until(&kept[4], i) - at(j),
                velocity,
            });
        }
    }
    let n = fits.len().max(1) as f32;
    let mut pulses: Vec<f32> = fits.iter().map(|f| f.pulse).collect();
    pulses.sort_by(f32::total_cmp);
    let report = AutoLearnReport {
        pulse_bpm: pulses.get(pulses.len() / 2).copied().unwrap_or(0.0),
        coverage: fits.iter().map(|f| f.coverage).sum::<f32>() / n,
        cycles,
        windows: fits.len(),
        used_reference: tmpl.is_some(),
        consistency,
        fit: fits.iter().map(|f| f.score).sum::<f32>() / n,
    };
    (pattern, report)
}

/// Grid de una plantilla de `meter` y `bars` (útil para medir compases).
pub(crate) fn grid_for(meter: TimeSignature, bars: u8) -> Grid {
    grid(&RhythmPattern::new("x", "", meter, bars))
}

/// Compases candidatos de una grabación, del más al menos claro: para cada
/// uno se busca, sin plantilla, el tempo con golpes más constantes. Mide la
/// calidad del ajuste en cada tramo (constancia × cobertura de la rejilla).
/// Distingue sobre todo la subdivisión binaria (2/4, 3/4, 4/4) de la ternaria
/// (6/8); entre 2/4 y 4/4 la diferencia suele ser pequeña.
pub fn meter_candidates(
    audio: &AudioLayers,
    candidates: &[TimeSignature],
) -> Vec<(TimeSignature, f32, f32, f32)> {
    let all = crate::identify::all_layers(audio);
    let active: [bool; 5] =
        std::array::from_fn(|l| all[l].len() as f64 >= 0.5 * audio.seconds.max(1.0));
    let wins = windows(audio);
    let beats = track_beats(audio);
    let mut out: Vec<(TimeSignature, f32, f32, f32)> = candidates
        .iter()
        .map(|&m| {
            let g = grid_for(m, 1);
            let fits: Vec<Fit> = wins
                .iter()
                .filter_map(|w| {
                    fit_window(
                        &w.onsets,
                        w.start,
                        w.len,
                        &g,
                        None,
                        &active,
                        &timing(&beats, FREE_RANGE),
                    )
                })
                .collect();
            let n = fits.len().max(1) as f32;
            let mut pulses: Vec<f32> = fits.iter().map(|f| f.pulse).collect();
            pulses.sort_by(f32::total_cmp);
            (
                m,
                fits.iter().map(|f| f.score).sum::<f32>() / n,
                fits.iter().map(|f| f.coverage).sum::<f32>() / n,
                pulses.get(pulses.len() / 2).copied().unwrap_or(0.0),
            )
        })
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learn::Onset;

    fn sig(n: u8, d: u8) -> TimeSignature {
        TimeSignature::new(n, d).unwrap()
    }

    /// Ataques de un patrón: (tic, capa) repetido `bars` veces a `bpm`, con
    /// el primer compás empezando en `t0` (no alineado).
    fn render(
        hits: &[(u32, usize)],
        bar_ticks: u32,
        bpm: f64,
        bars: usize,
        t0: f64,
    ) -> [Vec<Onset>; 5] {
        let tick = 60.0 / bpm / 960.0;
        let mut o: [Vec<Onset>; 5] = Default::default();
        for b in 0..bars {
            for &(at, l) in hits {
                o[l].push((t0 + (b as u32 * bar_ticks + at) as f64 * tick, 0.8));
            }
        }
        for v in &mut o {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        o
    }

    fn layers(o: &[Vec<Onset>; 5], seconds: f64) -> AudioLayers<'_> {
        AudioLayers {
            drums: [&o[0], &o[1], &o[2]],
            bass: &o[3],
            harmony: &o[4],
            seconds,
        }
    }

    #[test]
    fn learns_an_unaligned_six_eight_with_and_without_reference() {
        // 6/8: bombo en 1 y 4, caja en 3 y 6, rasgueo en 2, 3, 5 y 6, a
        // ≈100 negras con puntillo (150 negras), empezando a 0,83 s.
        let hits = [
            (0, 0),
            (1440, 0),
            (960, 1),
            (2400, 1),
            (480, 4),
            (960, 4),
            (1920, 4),
            (2400, 4),
            (0, 3),
            (1440, 3),
        ];
        let o = render(&hits, 2880, 150.0, 40, 0.83);
        let audio = layers(&o, 48.0);
        let mut reference = RhythmPattern::new("Ref", "", sig(6, 8), 1);
        reference.percussion = vec![
            DrumHit {
                at: 0,
                dur: 240,
                key: 36,
                velocity: 100,
            },
            DrumHit {
                at: 960,
                dur: 240,
                key: 38,
                velocity: 100,
            },
        ];
        for with_ref in [true, false] {
            let (p, r) = autolearn(
                &audio,
                None,
                &AutoLearnOptions {
                    name: "Aprendida",
                    genre: "Prueba",
                    source: Some("x.wav".into()),
                    meter: sig(6, 8),
                    bars: 1,
                    reference: with_ref.then_some(&reference),
                    threshold: 0.5,
                    tempo: None,
                },
            );
            assert_eq!(r.used_reference, with_ref);
            assert!((r.pulse_bpm - 100.0).abs() < 3.0, "{}", r.pulse_bpm);
            assert!(r.cycles >= 30, "{}", r.cycles);
            let kicks: Vec<u32> = p
                .percussion
                .iter()
                .filter(|h| h.key == 36)
                .map(|h| h.at)
                .collect();
            let snares: Vec<u32> = p
                .percussion
                .iter()
                .filter(|h| h.key == 38)
                .map(|h| h.at)
                .collect();
            assert_eq!(kicks, vec![0, 1440], "ref {with_ref}: {p:?}");
            assert_eq!(snares, vec![960, 2400]);
            let chords: Vec<u32> = p.harmony.iter().map(|h| h.at).collect();
            assert_eq!(chords, vec![480, 960, 1920, 2400]);
            assert_eq!(
                p.bass.iter().map(|h| h.at).collect::<Vec<_>>(),
                vec![0, 1440]
            );
            assert!(r.consistency[0] > 0.9);
            p.validate().unwrap();
        }
    }

    #[test]
    fn bass_degrees_from_transcribed_notes() {
        // 2/4 a 120: bajo Do en 1 y Sol en 2 sobre un acorde de Do mayor.
        let hits = [(0, 0), (0, 3), (960, 3), (480, 4), (1440, 4)];
        let o = render(&hits, 1920, 120.0, 30, 0.4);
        let mut bass = Vec::new();
        let mut other = Vec::new();
        for b in 0..30 {
            let t = 0.4 + b as f64;
            bass.push((t, t + 0.45, 36u8));
            bass.push((t + 0.5, t + 0.95, 43u8));
            for m in [60u8, 64, 67] {
                other.push((t, t + 1.0, m));
            }
        }
        let (p, _) = autolearn(
            &layers(&o, 31.0),
            Some(Notes {
                bass: &bass,
                other: &other,
            }),
            &AutoLearnOptions {
                name: "Base",
                genre: "",
                source: None,
                meter: sig(2, 4),
                bars: 1,
                reference: None,
                threshold: 0.5,
                tempo: None,
            },
        );
        let degrees: Vec<(u32, BassDegree)> = p.bass.iter().map(|h| (h.at, h.degree)).collect();
        assert_eq!(
            degrees,
            vec![(0, BassDegree::Root), (960, BassDegree::Fifth)]
        );
    }

    #[test]
    fn ternary_and_binary_meters_are_told_apart() {
        let six = [
            (0, 0),
            (1440, 0),
            (960, 1),
            (2400, 1),
            (480, 4),
            (960, 4),
            (1920, 4),
            (2400, 4),
        ];
        let o = render(&six, 2880, 150.0, 40, 0.3);
        let c = meter_candidates(&layers(&o, 48.0), &[sig(2, 4), sig(6, 8), sig(3, 4)]);
        assert_eq!(c[0].0, sig(6, 8), "{c:?}");
        // Cumbia en 2/4: bombo en los pulsos, caja a contratiempo, güira en semicorcheas.
        let two = [
            (0, 0),
            (960, 0),
            (480, 1),
            (1440, 1),
            (0, 2),
            (240, 2),
            (480, 2),
            (720, 2),
            (960, 2),
            (1200, 2),
            (1440, 2),
            (1680, 2),
        ];
        let o = render(&two, 1920, 100.0, 40, 0.3);
        let c = meter_candidates(&layers(&o, 50.0), &[sig(6, 8), sig(2, 4), sig(3, 4)]);
        assert_eq!(c[0].0, sig(2, 4), "{c:?}");
    }
}
