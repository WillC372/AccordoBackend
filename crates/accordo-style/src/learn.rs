//! Aprender una plantilla de ritmo desde una grabación de referencia.
//!
//! Entrada: las fuentes separadas de la grabación (batería, bajo y resto),
//! alineadas con la rejilla de compases del proyecto (el usuario coloca el
//! clip para que su primer tiempo fuerte caiga en una barra y fija el tempo).
//!
//! - Percusión: ataques de la batería en tres bandas (graves → bombo,
//!   medios → caja, agudos → platillo cerrado), cuantizados a semicorcheas.
//! - Acorde: ataques del resto de instrumentos (rasgueo o golpe).
//! - Bajo: notas transcritas del bajo y su grado respecto al acorde del
//!   compás, estimado con las notas del bajo y del resto.
//!
//! Por cada posición de la rejilla se conserva el golpe si aparece en al
//! menos la mitad de los compases analizados (por defecto). El resultado es
//! un punto de partida: hay que revisarlo y corregirlo antes de darlo por
//! válido. Solo se guarda el patrón rítmico, nunca la melodía ni el audio.

use accordo_domain::TimeSignature;
use rustfft::{FftPlanner, num_complex::Complex32};
use serde::Serialize;

use crate::convert::is_compound;
use crate::{BassDegree, BassHit, ChordHit, DrumHit, RhythmPattern};

/// Ataque detectado: instante (s) y fuerza relativa (0..1).
pub type Onset = (f64, f32);

/// Detecta ataques en la banda `[lo, hi)` Hz por flujo espectral.
pub fn onsets(samples: &[f32], sample_rate: u32, lo: f32, hi: f32) -> Vec<Onset> {
    const N: usize = 2048;
    const HOP: usize = 256;
    if samples.len() < N {
        return Vec::new();
    }
    let fft = FftPlanner::new().plan_fft_forward(N);
    let window: Vec<f32> = (0..N)
        .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / N as f32).cos())
        .collect();
    let bin = |f: f32| ((f * N as f32 / sample_rate as f32) as usize).min(N / 2);
    let (b0, b1) = (bin(lo).max(1), bin(hi).max(bin(lo) + 1));
    let mut prev: Vec<f32> = vec![0.0; b1 - b0];
    let mut flux = Vec::new();
    let mut buf = vec![Complex32::new(0.0, 0.0); N];
    for start in (0..samples.len() - N).step_by(HOP) {
        for (i, c) in buf.iter_mut().enumerate() {
            *c = Complex32::new(samples[start + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        let mut f = 0.0;
        for (k, p) in (b0..b1).zip(prev.iter_mut()) {
            let m = (1.0 + 100.0 * buf[k].norm()).ln();
            f += (m - *p).max(0.0);
            *p = m;
        }
        flux.push(f);
    }
    let max = flux.iter().cloned().fold(0.0f32, f32::max);
    if max <= 0.0 {
        return Vec::new();
    }
    // Umbral adaptativo: media local + margen relativo al máximo de los
    // ±1,5 s cercanos (no al de toda la grabación: un golpe muy fuerte no
    // debe borrar los rasgueos suaves de otra parte); picos separados ≥ 50 ms.
    let half = 8;
    let wide = (1.5 * sample_rate as f64 / HOP as f64) as usize;
    let local_max = sliding_max(&flux, wide);
    let min_gap = (0.05 * sample_rate as f64 / HOP as f64) as usize;
    let mut out: Vec<Onset> = Vec::new();
    let mut last: Option<usize> = None;
    for i in 1..flux.len().saturating_sub(1) {
        let (a, b) = (i.saturating_sub(half), (i + half).min(flux.len()));
        let mean = flux[a..b].iter().sum::<f32>() / (b - a) as f32;
        let v = flux[i];
        // Sin un mínimo absoluto, el ruido de un pasaje casi en silencio
        // contaría como ataques.
        let floor = 0.08 * local_max[i].max(0.1 * max);
        if v > flux[i - 1] && v >= flux[i + 1] && v > mean * 1.4 + floor {
            if last.is_some_and(|l| i - l < min_gap) {
                continue;
            }
            last = Some(i);
            // El ataque está en el centro del cambio entre ventanas.
            let t = (i * HOP + N / 2) as f64 / sample_rate as f64;
            out.push((t, (v / local_max[i].max(0.1 * max)).min(1.0)));
        }
    }
    out
}

/// Bandas de la batería y el sonido General MIDI que les corresponde.
pub const DRUM_BANDS: [(f32, f32, u8); 3] = [
    (30.0, 150.0, 36),
    (150.0, 5000.0, 38),
    (5000.0, 16000.0, 42),
];

/// Máximo de `x` en la ventana `[i − w, i + w]` para cada `i` (cola
/// monótona, lineal).
fn sliding_max(x: &[f32], w: usize) -> Vec<f32> {
    let n = x.len();
    let mut out = vec![0.0f32; n];
    let mut q: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    let mut next = 0;
    for (i, o) in out.iter_mut().enumerate() {
        let hi = (i + w).min(n.saturating_sub(1));
        while next <= hi && next < n {
            while q.back().is_some_and(|&b| x[b] <= x[next]) {
                q.pop_back();
            }
            q.push_back(next);
            next += 1;
        }
        while q.front().is_some_and(|&f| f + w < i) {
            q.pop_front();
        }
        *o = q.front().map_or(0.0, |&f| x[f]);
    }
    out
}

/// Ataques de batería clasificados en bombo, caja y platillo según cómo se
/// reparte el aumento de energía entre bandas justo después de cada ataque
/// (un golpe puede ser a la vez bombo y platillo). Los bombos tapados por
/// golpes más ruidosos se recuperan buscando ataques solo en los graves.
pub fn drum_onsets(samples: &[f32], sample_rate: u32) -> [Vec<Onset>; 3] {
    const N: usize = 2048;
    let mut out: [Vec<Onset>; 3] = Default::default();
    let fft = FftPlanner::new().plan_fft_forward(N);
    let energy = |at: isize| -> [f32; 3] {
        let mut buf: Vec<Complex32> = (0..N)
            .map(|i| {
                let j = at + i as isize;
                let x = if j >= 0 {
                    samples.get(j as usize).copied().unwrap_or(0.0)
                } else {
                    0.0
                };
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos();
                Complex32::new(x * w, 0.0)
            })
            .collect();
        fft.process(&mut buf);
        let mut e = [0.0f32; 3];
        for (k, c) in buf.iter().enumerate().take(N / 2) {
            let f = k as f32 * sample_rate as f32 / N as f32;
            for (b, &(lo, hi, _)) in DRUM_BANDS.iter().enumerate() {
                if f >= lo && f < hi {
                    e[b] += c.norm_sqr();
                }
            }
        }
        e
    };
    let broad = onsets(samples, sample_rate, 30.0, 16_000.0);
    for &(t, strength) in &broad {
        let at = (t * sample_rate as f64) as isize;
        let post = energy(at - (0.005 * sample_rate as f64) as isize);
        let pre = energy(at - N as isize - (0.01 * sample_rate as f64) as isize);
        let rise: Vec<f32> = post
            .iter()
            .zip(&pre)
            .map(|(a, b)| (a - b).max(0.0))
            .collect();
        let total: f32 = rise.iter().sum();
        if total <= 0.0 {
            continue;
        }
        let frac: Vec<f32> = rise.iter().map(|r| r / total).collect();
        if frac[0] > 0.35 {
            out[0].push((t, strength));
        }
        if frac[1] > 0.45 && frac[0] < 0.6 {
            out[1].push((t, strength));
        }
        if frac[2] > 0.4 {
            out[2].push((t, strength));
        }
    }
    // En toda la banda, el flujo de una caja o un platillo (miles de
    // frecuencias) puede tapar al de un bombo (unas pocas): los ataques graves
    // se buscan también solos y se añaden los que no se detectaron (un
    // ataque visto en toda la banda ya se clasificó: no se duplica).
    let (lo, hi, _) = DRUM_BANDS[0];
    for (t, strength) in onsets(samples, sample_rate, lo, hi) {
        if strength >= 0.3 && !broad.iter().any(|(u, _)| (u - t).abs() < 0.05) {
            out[0].push((t, strength));
        }
    }
    out[0].sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Nota transcrita: inicio (s), fin (s) y altura MIDI.
pub type TimedNote = (f64, f64, u8);

pub struct LearnInput<'a> {
    pub name: &'a str,
    pub genre: &'a str,
    pub source: Option<String>,
    pub meter: TimeSignature,
    /// Compases de la plantilla (1..=4).
    pub pattern_bars: u8,
    /// Inicio (s) de cada compás analizado y fin del último (n + 1 valores).
    pub bar_seconds: &'a [f64],
    /// Ataques de batería por banda (en el orden de [`DRUM_BANDS`]).
    pub drums: [&'a [Onset]; 3],
    pub harmony: &'a [Onset],
    pub bass: &'a [TimedNote],
    /// Notas del resto de instrumentos (para estimar el acorde de cada compás).
    pub other: &'a [TimedNote],
    /// Fracción mínima de compases en que debe aparecer un golpe.
    pub threshold: f32,
}

/// Coherencia de cada capa: proporción media de compases en que aparecen
/// los golpes conservados (1 = idénticos en todos los compases).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnReport {
    pub bars_analyzed: usize,
    pub drums: f32,
    pub harmony: f32,
    pub bass: f32,
}

/// Raíz (clase de altura) del acorde mayor o menor que mejor encaja con las notas.
pub fn chord_root(notes: &[TimedNote], from: f64, to: f64) -> Option<(u8, bool)> {
    let mut pcs = [0.0f64; 12];
    for &(s, e, m) in notes {
        let overlap = e.min(to) - s.max(from);
        if overlap > 0.0 {
            pcs[(m % 12) as usize] += overlap;
        }
    }
    if pcs.iter().sum::<f64>() <= 0.0 {
        return None;
    }
    let mut best = (f64::MIN, 0u8, false);
    for root in 0..12u8 {
        for minor in [false, true] {
            let third = (root + if minor { 3 } else { 4 }) % 12;
            let fifth = (root + 7) % 12;
            let score = pcs[root as usize] * 1.2 + pcs[third as usize] + pcs[fifth as usize]
                - 0.3 * pcs.iter().sum::<f64>();
            if score > best.0 {
                best = (score, root, minor);
            }
        }
    }
    Some((best.1, best.2))
}

pub fn learn(input: &LearnInput) -> (RhythmPattern, LearnReport) {
    let meter = input.meter;
    let bars = input.pattern_bars.clamp(1, 4) as usize;
    let bar_ticks = meter.bar_ticks();
    let beat = meter.beat_ticks() * if is_compound(meter) { 3 } else { 1 };
    let step = beat / if is_compound(meter) { 6 } else { 4 };
    let steps = (bar_ticks / step) as usize;
    let n = input.bar_seconds.len().saturating_sub(1);
    let mut pattern = RhythmPattern::new(input.name, input.genre, meter, bars as u8);
    pattern.source = input.source.clone();
    let mut report = LearnReport {
        bars_analyzed: n,
        drums: 0.0,
        harmony: 0.0,
        bass: 0.0,
    };
    if n == 0 {
        return (pattern, report);
    }
    // Compases analizados por compás de la plantilla.
    let occurrences: Vec<usize> = (0..bars)
        .map(|b| (0..n).filter(|i| i % bars == b).count())
        .collect();
    // Posición (compás analizado, paso) de un instante.
    let locate = |t: f64| -> Option<(usize, usize)> {
        let i = input
            .bar_seconds
            .windows(2)
            .position(|w| t >= w[0] - 0.02 && t < w[1] - 0.02)?;
        let (a, b) = (input.bar_seconds[i], input.bar_seconds[i + 1]);
        let frac = ((t - a) / (b - a)).max(0.0);
        let s = (frac * steps as f64).round() as usize;
        if s >= steps {
            // Cae sobre la barra siguiente.
            return (i + 1 < n).then_some((i + 1, 0));
        }
        Some((i, s))
    };
    // Acumula (cuenta, fuerza) por (compás de plantilla, paso).
    let collect = |events: &mut dyn Iterator<Item = (f64, f32)>| {
        let mut acc = vec![vec![(0usize, 0.0f32); steps]; bars];
        let mut seen = vec![vec![usize::MAX; steps]; bars];
        for (t, s) in events {
            if let Some((i, st)) = locate(t) {
                let pb = i % bars;
                if seen[pb][st] != i {
                    seen[pb][st] = i;
                    acc[pb][st].0 += 1;
                    acc[pb][st].1 += s;
                }
            }
        }
        acc
    };
    let keep = |acc: &Vec<Vec<(usize, f32)>>| -> (Vec<(usize, usize, u8)>, f32) {
        let mut hits = Vec::new();
        let mut consistency = Vec::new();
        for (pb, row) in acc.iter().enumerate() {
            for (st, &(count, strength)) in row.iter().enumerate() {
                let frac = count as f32 / occurrences[pb].max(1) as f32;
                if count > 0 && frac >= input.threshold {
                    let vel = 50.0 + 70.0 * (strength / count as f32);
                    hits.push((pb, st, vel.round().clamp(1.0, 127.0) as u8));
                    consistency.push(frac.min(1.0));
                }
            }
        }
        let c = if consistency.is_empty() {
            0.0
        } else {
            consistency.iter().sum::<f32>() / consistency.len() as f32
        };
        (hits, c)
    };
    let at = |pb: usize, st: usize| (pb as u64 * bar_ticks + st as u64 * step) as u32;

    // Percusión.
    let mut drum_c = Vec::new();
    for (band, &(_, _, key)) in DRUM_BANDS.iter().enumerate() {
        let acc = collect(&mut input.drums[band].iter().copied());
        let (hits, c) = keep(&acc);
        if !hits.is_empty() {
            drum_c.push(c);
        }
        for (pb, st, vel) in hits {
            pattern.percussion.push(DrumHit {
                at: at(pb, st),
                dur: step as u32,
                key,
                velocity: vel,
            });
        }
    }
    report.drums = if drum_c.is_empty() {
        0.0
    } else {
        drum_c.iter().sum::<f32>() / drum_c.len() as f32
    };

    // Acorde: cada golpe dura hasta el siguiente.
    let acc = collect(&mut input.harmony.iter().copied());
    let (hits, c) = keep(&acc);
    report.harmony = c;
    let total = bars as u64 * bar_ticks;
    for (k, &(pb, st, vel)) in hits.iter().enumerate() {
        let start = at(pb, st) as u64;
        let next = hits.get(k + 1).map_or(total, |h| at(h.0, h.1) as u64);
        pattern.harmony.push(ChordHit {
            at: start as u32,
            dur: (next - start).max(step) as u32,
            velocity: vel,
        });
    }

    // Bajo: grado más frecuente en cada posición conservada.
    let roots: Vec<Option<(u8, bool)>> = (0..n)
        .map(|i| {
            let (a, b) = (input.bar_seconds[i], input.bar_seconds[i + 1]);
            let all: Vec<TimedNote> = input.bass.iter().chain(input.other).copied().collect();
            chord_root(&all, a, b)
        })
        .collect();
    let mut degrees = vec![vec![[0usize; 5]; steps]; bars];
    let mut bass_events = Vec::new();
    for &(s, _, m) in input.bass {
        let Some((i, st)) = locate(s) else { continue };
        bass_events.push((s, 1.0f32));
        let Some((root, minor)) = roots[i] else {
            continue;
        };
        // Nota más grave del compás como referencia de la raíz.
        let (a, b) = (input.bar_seconds[i], input.bar_seconds[i + 1]);
        let lowest = input
            .bass
            .iter()
            .filter(|n| n.0 >= a - 0.02 && n.0 < b)
            .map(|n| n.2)
            .min()
            .unwrap_or(m);
        let interval = (m as i32 - root as i32).rem_euclid(12);
        let degree = match interval {
            0 if m >= lowest + 12 => BassDegree::Octave,
            0 => BassDegree::Root,
            7 if m < lowest + 7 && lowest % 12 != root => BassDegree::LowFifth,
            7 | 6 => BassDegree::Fifth,
            3 | 4 if !minor || interval == 3 => BassDegree::Third,
            _ => BassDegree::Root,
        };
        let idx = [
            BassDegree::Root,
            BassDegree::Third,
            BassDegree::Fifth,
            BassDegree::Octave,
            BassDegree::LowFifth,
        ]
        .iter()
        .position(|d| *d == degree)
        .unwrap();
        degrees[i % bars][st][idx] += 1;
    }
    let acc = collect(&mut bass_events.into_iter());
    let (hits, c) = keep(&acc);
    report.bass = c;
    for (k, &(pb, st, vel)) in hits.iter().enumerate() {
        let start = at(pb, st) as u64;
        let next = hits.get(k + 1).map_or(total, |h| at(h.0, h.1) as u64);
        let d = degrees[pb][st];
        let best = (0..5).max_by_key(|&j| d[j]).unwrap_or(0);
        let degree = [
            BassDegree::Root,
            BassDegree::Third,
            BassDegree::Fifth,
            BassDegree::Octave,
            BassDegree::LowFifth,
        ][best];
        pattern.bass.push(BassHit {
            at: start as u32,
            dur: (next - start).max(step) as u32,
            degree,
            velocity: vel,
        });
    }
    pattern.notes = format!(
        "Aprendida de {n} compases. Coherencia: percusión {:.0} %, acorde {:.0} %, bajo {:.0} %. Revisar antes de validar.",
        report.drums * 100.0,
        report.harmony * 100.0,
        report.bass * 100.0
    );
    (pattern, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 44_100;

    /// Golpe sintético: bombo (seno de 60 Hz con caída), caja (cuerpo de
    /// 180 Hz y ruido filtrado por debajo de ≈3 kHz) o platillo (ruido agudo).
    fn hit(buf: &mut [f32], t: f64, kind: u8) {
        let start = (t * SR as f64) as usize;
        let mut seed = 12345u32.wrapping_add(start as u32);
        let (mut low, mut prev) = (0.0f32, 0.0f32);
        // 0,3 s: la caída llega a silencio sin cortes bruscos.
        for i in 0..(0.3 * SR as f64) as usize {
            let Some(s) = buf.get_mut(start + i) else {
                break;
            };
            let x = i as f32 / SR as f32;
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = (seed >> 16) as f32 / 32_768.0 - 1.0;
            low += 0.35 * (noise - low);
            let high = noise - prev;
            prev = noise;
            *s += match kind {
                0 => (std::f32::consts::TAU * 60.0 * x).sin() * (-x * 30.0).exp() * 0.8,
                1 => {
                    ((std::f32::consts::TAU * 180.0 * x).sin() * 0.3 + low * 0.8)
                        * (-x * 40.0).exp()
                }
                _ => high * (-x * 80.0).exp() * 0.3,
            };
        }
    }

    #[test]
    fn detects_band_onsets() {
        let mut buf = vec![0.0f32; SR as usize * 2];
        for t in [0.25, 0.75, 1.25] {
            hit(&mut buf, t, 0);
        }
        let low = onsets(&buf, SR, DRUM_BANDS[0].0, DRUM_BANDS[0].1);
        let times: Vec<f64> = low.iter().map(|o| o.0).collect();
        assert_eq!(times.len(), 3, "{times:?}");
        for (got, want) in times.iter().zip([0.25, 0.75, 1.25]) {
            assert!((got - want).abs() < 0.03, "{got} vs {want}");
        }
        assert!(onsets(&vec![0.0; SR as usize], SR, 30.0, 150.0).is_empty());
    }

    #[test]
    fn learns_a_two_four_pattern_from_audio_onsets() {
        // 2/4 a 120: bombo en el 1, caja en el «y» del 1 y en el 2, durante 8
        // compases; un compás tiene un golpe de más (no debe entrar).
        let bar = 1.0;
        let mut buf = vec![0.0f32; SR as usize * 9];
        for b in 0..8 {
            let t0 = 0.5 + b as f64 * bar;
            hit(&mut buf, t0, 0);
            hit(&mut buf, t0 + 0.25, 1);
            hit(&mut buf, t0 + 0.5, 1);
            if b == 3 {
                hit(&mut buf, t0 + 0.75, 0);
            }
        }
        let [low, mid, high] = drum_onsets(&buf, SR);
        let bar_seconds: Vec<f64> = (0..=8).map(|b| 0.5 + b as f64 * bar).collect();
        // Bajo: raíz en el 1 y quinta en el 2; acordes Do mayor.
        let mut bass = Vec::new();
        let mut other = Vec::new();
        for b in 0..8 {
            let t0 = 0.5 + b as f64;
            bass.push((t0, t0 + 0.45, 36u8));
            bass.push((t0 + 0.5, t0 + 0.95, 43u8));
            for m in [60u8, 64, 67] {
                other.push((t0, t0 + 0.9, m));
            }
        }
        let input = LearnInput {
            name: "Prueba",
            genre: "prueba",
            source: Some("sintético".into()),
            meter: TimeSignature::new(2, 4).unwrap(),
            pattern_bars: 1,
            bar_seconds: &bar_seconds,
            drums: [&low, &mid, &high],
            harmony: &[],
            bass: &bass,
            other: &other,
            threshold: 0.5,
        };
        let (p, report) = learn(&input);
        assert!(p.validate().is_ok());
        assert_eq!(report.bars_analyzed, 8);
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
        assert_eq!(kicks, [0], "{:?}", p.percussion);
        assert_eq!(snares, [480, 960], "{:?}", p.percussion);
        assert!(
            p.percussion.iter().all(|h| h.key != 42),
            "{:?}",
            p.percussion
        );
        let bass: Vec<(u32, BassDegree)> = p.bass.iter().map(|h| (h.at, h.degree)).collect();
        assert_eq!(bass, [(0, BassDegree::Root), (960, BassDegree::Fifth)]);
        assert!(report.drums > 0.9 && report.bass > 0.9);
        assert!(!p.validated && p.notes.contains("Revisar"));
    }

    #[test]
    fn chord_roots() {
        let notes = [(0.0, 1.0, 57u8), (0.0, 1.0, 60), (0.0, 1.0, 64)];
        assert_eq!(chord_root(&notes, 0.0, 1.0), Some((9, true)));
        let g = [(0.0, 1.0, 43u8), (0.0, 1.0, 59), (0.0, 1.0, 62)];
        assert_eq!(chord_root(&g, 0.0, 1.0), Some((7, false)));
        assert_eq!(chord_root(&[], 0.0, 1.0), None);
    }

    #[test]
    fn kicks_are_not_masked_by_noisy_snares() {
        // Bombo suave (55 Hz) y caja de ruido blanco fuerte, alternados cada 0,4 s.
        let sr = 44_100u32;
        let mut x = vec![0.0f32; sr as usize * 8];
        let mut seed = 9u32;
        for k in 0..20 {
            let t0 = k * sr as usize * 4 / 10;
            for i in 0..(sr as usize / 4) {
                let tt = i as f32 / sr as f32;
                let v = if k % 2 == 0 {
                    (std::f32::consts::TAU * 55.0 * tt).sin() * (-tt * 12.0).exp() * 0.3
                } else {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    ((seed >> 16) as f32 / 32_768.0 - 1.0) * (-tt * 20.0).exp() * 0.8
                };
                x[t0 + i] += v;
            }
        }
        let d = drum_onsets(&x, sr);
        assert!(d[0].len() >= 9, "bombos: {}", d[0].len());
        // Los bombos recuperados caen donde suenan (cada 0,8 s), no en la caja.
        for (t, _) in &d[0] {
            let phase = (t / 0.8).fract();
            assert!(!(0.3..0.7).contains(&phase), "{t}");
        }
    }

    #[test]
    fn soft_strums_far_from_a_loud_hit_are_detected() {
        // Un golpe muy fuerte al principio y, 5 s después, rasgueos 20 veces
        // más suaves cada 0,25 s.
        let sr = 44_100u32;
        let mut x = vec![0.0f32; sr as usize * 12];
        let burst = |x: &mut Vec<f32>, t: f64, amp: f32| {
            let i0 = (t * sr as f64) as usize;
            for i in 0..2000 {
                let tt = i as f32 / sr as f32;
                x[i0 + i] += amp * (std::f32::consts::TAU * 330.0 * tt).sin() * (-tt * 30.0).exp();
            }
        };
        burst(&mut x, 0.5, 1.0);
        let mut t = 5.0;
        let mut n = 0;
        while t < 11.0 {
            burst(&mut x, t, 0.05);
            t += 0.25;
            n += 1;
        }
        let o = onsets(&x, sr, 100.0, 8000.0);
        let soft = o.iter().filter(|(t, _)| *t > 4.9).count();
        assert!(soft as f64 >= 0.9 * n as f64, "{soft} de {n}");
        assert!(
            sliding_max(&[1.0, 3.0, 2.0, 0.0, 0.0, 5.0], 1) == vec![3.0, 3.0, 3.0, 2.0, 5.0, 5.0]
        );
    }
}
