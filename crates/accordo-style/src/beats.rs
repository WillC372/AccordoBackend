//! Seguimiento de pulsos con programación dinámica (D. P. W. Ellis, «Beat
//! Tracking by Dynamic Programming», 2007).
//!
//! 1. Envolvente de ataques a 100 cuadros por segundo, a partir de los
//!    ataques de cada capa (ponderados: el bombo y el bajo marcan más el pulso).
//! 2. Período global: autocorrelación de la envolvente, ponderada por una
//!    preferencia suave alrededor de 110 pulsos por minuto.
//! 3. Pulsos: el camino que mejor cae sobre ataques fuertes con separaciones
//!    cercanas al período, lo que admite que el tempo varíe (música en vivo).
//!
//! El resultado es la «fase de pulso» continua de cada instante: el pulso 3,5
//! es la mitad entre el tercer y el cuarto pulso, aunque el tempo cambie.

use crate::learn::Onset;

/// Cuadros por segundo de la envolvente.
const FPS: f64 = 100.0;

/// Pulsos detectados.
#[derive(Clone, Debug, PartialEq)]
pub struct Beats {
    /// Instante de cada pulso (s), en orden.
    pub times: Vec<f64>,
}

impl Beats {
    /// Pulsos por minuto medianos.
    pub fn bpm(&self) -> f64 {
        let mut d: Vec<f64> = self.times.windows(2).map(|w| w[1] - w[0]).collect();
        if d.is_empty() {
            return 0.0;
        }
        d.sort_by(f64::total_cmp);
        60.0 / d[d.len() / 2]
    }

    /// Fase de pulso continua de `t` (None fuera de los pulsos detectados).
    pub fn phase(&self, t: f64) -> Option<f64> {
        let i = self.times.partition_point(|&b| b <= t);
        if i == 0 || i >= self.times.len() {
            return None;
        }
        let (a, b) = (self.times[i - 1], self.times[i]);
        Some((i - 1) as f64 + (t - a) / (b - a))
    }

    /// Instante de una fase de pulso (interpolado).
    pub fn time(&self, phase: f64) -> Option<f64> {
        let i = phase.floor();
        if i < 0.0 || i as usize + 1 >= self.times.len() {
            return None;
        }
        let (a, b) = (self.times[i as usize], self.times[i as usize + 1]);
        Some(a + (phase - i) * (b - a))
    }
}

/// Envolvente de ataques suavizada a [`FPS`] cuadros por segundo.
pub fn envelope(layers: &[(&[Onset], f32)], seconds: f64) -> Vec<f32> {
    let n = (seconds * FPS).ceil() as usize + 1;
    let mut env = vec![0.0f32; n];
    for (onsets, weight) in layers {
        for &(t, s) in *onsets {
            let i = (t * FPS).round() as usize;
            if i < n {
                env[i] += s * weight;
            }
        }
    }
    // Suavizado gaussiano (σ = 2 cuadros = 20 ms).
    let k: Vec<f32> = (-6i32..=6).map(|i| (-(i * i) as f32 / 8.0).exp()).collect();
    let mut out = vec![0.0f32; n];
    for (i, o) in out.iter_mut().enumerate() {
        for (j, w) in k.iter().enumerate() {
            let idx = i as i64 + j as i64 - 6;
            if idx >= 0 && (idx as usize) < n {
                *o += env[idx as usize] * w;
            }
        }
    }
    // Normalizada a desviación típica 1.
    let mean = out.iter().sum::<f32>() / n as f32;
    let sd = (out.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n as f32).sqrt();
    if sd > 0.0 {
        for o in &mut out {
            *o /= sd;
        }
    }
    out
}

/// Período (en cuadros) por autocorrelación con preferencia alrededor de
/// `center` pulsos por minuto, dentro de `[lo, hi]`.
pub fn period(env: &[f32], (lo, hi): (f64, f64), center: f64) -> Option<f64> {
    let min_lag = (60.0 * FPS / hi).floor() as usize;
    let max_lag = (60.0 * FPS / lo).ceil() as usize;
    if env.len() < max_lag * 2 {
        return None;
    }
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let x: Vec<f32> = env.iter().map(|v| v - mean).collect();
    let mut best = (f64::MIN, 0usize);
    let ac = |lag: usize| -> f64 {
        x.iter()
            .zip(&x[lag..])
            .map(|(a, b)| (a * b) as f64)
            .sum::<f64>()
            / (x.len() - lag) as f64
    };
    for lag in min_lag.max(1)..=max_lag {
        let bpm = 60.0 * FPS / lag as f64;
        let w = (-0.5 * ((bpm / center).ln() / 0.6).powi(2)).exp();
        let v = ac(lag) * w;
        if v > best.0 {
            best = (v, lag);
        }
    }
    if best.1 == 0 {
        return None;
    }
    // Interpolación parabólica del pico.
    let l = best.1;
    let (a, b, c) = (ac(l - 1), ac(l), ac(l + 1));
    let den = a - 2.0 * b + c;
    let off = if den.abs() > 1e-12 {
        0.5 * (a - c) / den
    } else {
        0.0
    };
    Some(l as f64 + off.clamp(-0.5, 0.5))
}

/// Pulsos por programación dinámica sobre la envolvente con período `tau`
/// (cuadros). `tightness` castiga separaciones lejos del período.
pub fn track(env: &[f32], tau: f64, tightness: f64) -> Vec<f64> {
    let n = env.len();
    if n == 0 || tau < 2.0 {
        return Vec::new();
    }
    // score[t] = env[t] + max(0, max_p score[p] − tightness·ln²((t−p)/τ)).
    let mut score = vec![0.0f64; n];
    let mut back = vec![usize::MAX; n];
    let lo = ((tau / 2.0).round() as usize).max(1);
    let hi = (2.0 * tau).round() as usize;
    for t in 0..n {
        let mut best = (0.0f64, usize::MAX);
        for d in lo..=hi.min(t) {
            let p = t - d;
            let v = score[p] - tightness * ((d as f64 / tau).ln()).powi(2);
            if v > best.0 {
                best = (v, p);
            }
        }
        score[t] = env[t] as f64 + best.0;
        back[t] = best.1;
    }
    // Último pulso: el mejor puntaje en el último período.
    let start = n.saturating_sub(tau.round() as usize + 1);
    let mut t = (start..n)
        .max_by(|&a, &b| score[a].total_cmp(&score[b]))
        .unwrap();
    let mut out = vec![t as f64 / FPS];
    while back[t] != usize::MAX {
        t = back[t];
        out.push(t as f64 / FPS);
    }
    out.reverse();
    out
}

/// Pulsos de una grabación a partir de los ataques de sus capas.
pub fn beats(layers: &[(&[Onset], f32)], seconds: f64, range: (f64, f64)) -> Option<Beats> {
    let env = envelope(layers, seconds);
    let tau = period(&env, range, 110.0)?;
    let times = track(&env, tau, 100.0);
    (times.len() >= 4).then_some(Beats { times })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_a_drifting_tempo() {
        // Pulso que acelera de 100 a 120 en 40 s, con ataques en cada pulso y
        // contratiempos más débiles.
        let mut t = 0.5;
        let mut truth = Vec::new();
        let mut kick = Vec::new();
        let mut off = Vec::new();
        while t < 40.0 {
            let bpm = 100.0 + 20.0 * t / 40.0;
            let p = 60.0 / bpm;
            truth.push(t);
            kick.push((t, 1.0));
            off.push((t + p / 2.0, 0.5));
            t += p;
        }
        let b = beats(&[(&kick, 1.0), (&off, 1.0)], 41.0, (50.0, 200.0)).unwrap();
        // Cada pulso verdadero (salvo los extremos) tiene uno detectado a ≤ 30 ms.
        let hits = truth[2..truth.len() - 2]
            .iter()
            .filter(|t| b.times.iter().any(|d| (d - *t).abs() < 0.03))
            .count();
        assert!(
            hits as f64 >= 0.95 * (truth.len() - 4) as f64,
            "{hits} de {}",
            truth.len() - 4
        );
        assert!((b.bpm() - 110.0).abs() < 8.0, "{}", b.bpm());
        // La fase de pulso es continua: el contratiempo cae en x,5.
        let ph = b.phase(off[20].0).unwrap();
        assert!((ph.fract() - 0.5).abs() < 0.08, "{ph}");
        assert!((b.time(b.phase(12.34).unwrap()).unwrap() - 12.34).abs() < 1e-9);
    }

    #[test]
    fn nothing_to_track() {
        assert!(beats(&[], 10.0, (50.0, 200.0)).is_none());
    }
}
