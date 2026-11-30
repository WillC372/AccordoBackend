//! Identificar el ritmo de una grabación comparándola con las plantillas.
//!
//! No es un modelo entrenado: es una comparación de patrones. La grabación
//! se separa en capas (bombo, caja y platillos de la batería, bajo y el
//! golpe del acompañamiento) y se reduce a sus ataques. Se recorre en tramos
//! cortos (el tempo en vivo cambia) y, en cada tramo y para cada plantilla,
//! se busca el tempo, la fase y el compás de arranque en que los ataques,
//! doblados sobre la duración de la plantilla, mejor se parecen a sus golpes
//! (correlación de Pearson por capa). La puntuación de una plantilla es la
//! media de sus tramos, multiplicada por la raíz de la fracción de ataques
//! que caen en la rejilla (un tempo equivocado deja muchos fuera).
//!
//! Para explicar el resultado se dice, por capa, qué golpes de la plantilla
//! se oyen, cuáles faltan y qué se oye que la plantilla no tiene, y qué
//! separa a los dos ritmos más parecidos. Solo se reconocen los ritmos que
//! tienen plantilla en la biblioteca.

use serde::Serialize;
use uuid::Uuid;

use std::sync::Arc;

use crate::RhythmPattern;
use crate::beats::Beats;
use crate::convert::is_compound;
use crate::learn::Onset;

/// Ataques de cada capa de la grabación.
pub struct AudioLayers<'a> {
    /// Bombo, caja y platillos (bandas de [`crate::learn::DRUM_BANDS`]).
    pub drums: [&'a [Onset]; 3],
    pub bass: &'a [Onset],
    pub harmony: &'a [Onset],
    /// Duración analizada (s).
    pub seconds: f64,
}

pub(crate) const LAYERS: [&str; 5] = ["Bombo", "Caja", "Platillos", "Bajo", "Acorde"];
/// Duración y salto de los tramos (s).
pub(crate) const WINDOW: f64 = 6.0;
pub(crate) const HOP: f64 = 3.0;
/// Tolerancia de un ataque respecto a la rejilla, en pasos.
pub(crate) const TOLERANCE: f64 = 0.25;
const PHASES: usize = 5;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerMatch {
    pub layer: String,
    /// Parecido de 0 a 1 (correlación; 0 si la capa no coincide).
    pub score: f32,
    /// Golpes de la plantilla que se oyen.
    pub matched: Vec<String>,
    /// Golpes de la plantilla que no se oyen.
    pub missing: Vec<String>,
    /// Golpes que se oyen y la plantilla no tiene.
    pub extra: Vec<String>,
    pub in_pattern: bool,
    pub in_audio: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub pattern_id: Uuid,
    pub name: String,
    pub genre: String,
    pub genre_id: Option<String>,
    pub meter: (u8, u8),
    pub validated: bool,
    /// Puntuación de 0 a 1.
    pub score: f32,
    /// Pulsos por minuto del mejor ajuste (negra, negra con puntillo…).
    pub pulse_bpm: f32,
    /// Fracción de ataques que cae en la rejilla.
    pub coverage: f32,
    pub layers: Vec<LayerMatch>,
    /// Rasgos melódicos de la ficha del ritmo comprobados en la melodía.
    pub melodic: Vec<crate::melodic::TraitCheck>,
    /// Puntuación solo por el ritmo (antes de los rasgos melódicos).
    pub rhythm_score: f32,
    pub explanation: Vec<String>,
}

/// Lo que se sabe de la melodía y la tonalidad de la grabación.
#[derive(Default)]
pub struct Melodic<'a> {
    pub key: Option<&'a accordo_domain::KeySignature>,
    pub melody: Option<&'a accordo_analysis::melody::MelodyFeatures>,
}

/// Cuánto puede restar a la puntuación incumplir todos los rasgos melódicos
/// de la ficha.
pub const MELODIC_WEIGHT: f32 = 0.3;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identification {
    /// De más a menos parecida.
    pub candidates: Vec<Candidate>,
    pub summary: Vec<String>,
    pub windows: usize,
}

/// Banda de la batería (0 bombo, 1 caja, 2 platillos) en la que suena un
/// sonido General MIDI de percusión.
pub fn drum_band(key: u8) -> usize {
    match key {
        35 | 36 | 41 | 43 | 45 | 64 | 66 => 0,
        42 | 44 | 46 | 49 | 51..=55 | 57 | 59 | 69 | 70 | 73 | 74 | 75 | 80..=82 => 2,
        _ => 1,
    }
}

pub(crate) struct Grid {
    pub(crate) steps: usize,
    pub(crate) steps_per_bar: usize,
    /// Pasos por pulso.
    pub(crate) sub: usize,
    pub(crate) step_ticks: u64,
    pub(crate) beat_ticks: u64,
    pub(crate) compound: bool,
}

pub(crate) fn grid(p: &RhythmPattern) -> Grid {
    let compound = is_compound(p.meter);
    let beat_ticks = p.meter.beat_ticks() * if compound { 3 } else { 1 };
    let sub = if compound { 6 } else { 4 };
    let step_ticks = beat_ticks / sub as u64;
    let steps_per_bar = (p.meter.bar_ticks() / step_ticks) as usize;
    Grid {
        steps: steps_per_bar * p.bars.max(1) as usize,
        steps_per_bar,
        sub,
        step_ticks,
        beat_ticks,
        compound,
    }
}

/// Golpes de cada capa de la plantilla sobre la rejilla (fuerza 0..1).
pub(crate) fn template(p: &RhythmPattern, g: &Grid) -> [Vec<f32>; 5] {
    let mut v: [Vec<f32>; 5] = std::array::from_fn(|_| vec![0.0; g.steps]);
    let mut put = |layer: usize, at: u32, vel: u8| {
        let s = ((at as f64 / g.step_ticks as f64).round() as usize) % g.steps;
        v[layer][s] = v[layer][s].max(vel as f32 / 127.0);
    };
    for h in &p.percussion {
        put(drum_band(h.key), h.at, h.velocity);
    }
    for h in &p.bass {
        put(3, h.at, h.velocity);
    }
    for h in &p.harmony {
        put(4, h.at, h.velocity);
    }
    v
}

/// Nombre de un paso de la rejilla («pulso 2», «pulso 1, contratiempo»…).
pub(crate) fn step_name(g: &Grid, s: usize) -> String {
    let bar = s / g.steps_per_bar + 1;
    let within = s % g.steps_per_bar;
    let beat = within / g.sub + 1;
    let k = within % g.sub;
    let place = match (g.compound, k) {
        (_, 0) => String::new(),
        (false, 2) => ", contratiempo".into(),
        (false, k) => format!(", {}.ª semicorchea", k + 1),
        (true, k) if k % 2 == 0 => format!(", {}.ª corchea", k / 2 + 1),
        (true, k) => format!(", {}.ª semicorchea", k + 1),
    };
    if g.steps > g.steps_per_bar {
        format!("compás {bar}, pulso {beat}{place}")
    } else {
        format!("pulso {beat}{place}")
    }
}

pub(crate) fn pulse_name(p: &RhythmPattern, g: &Grid) -> &'static str {
    match (g.compound, p.meter.denominator) {
        (true, 8) => "negras con puntillo",
        (true, 16) => "corcheas con puntillo",
        (true, _) => "blancas con puntillo",
        (false, 2) => "blancas",
        (false, 8) => "corcheas",
        (false, 16) => "semicorcheas",
        _ => "negras",
    }
}

/// Cómo se pasa del tiempo a pasos de la rejilla de una plantilla.
#[derive(Clone, Debug)]
pub(crate) enum Map {
    /// Tempo fijo en el tramo: el instante `t` cae en el paso
    /// `(t − off) / step_sec`.
    Grid { off: f64, step_sec: f64 },
    /// Sobre los pulsos detectados: un pulso de la plantilla dura `ratio`
    /// pulsos detectados y tiene `sub` pasos; `start` es el inicio del tramo.
    Beat {
        beats: Arc<Beats>,
        start: f64,
        ratio: f64,
        sub: f64,
    },
}

impl Map {
    /// Paso fraccionario del instante `t` (relativo al tramo).
    pub(crate) fn pos(&self, t: f64) -> Option<f64> {
        match self {
            Map::Grid { off, step_sec } => Some((t - off) / step_sec),
            Map::Beat {
                beats,
                start,
                ratio,
                sub,
            } => beats.phase(start + t).map(|p| p / ratio * sub),
        }
    }

    /// Instante (relativo al tramo) del paso fraccionario `k`.
    pub(crate) fn time(&self, k: f64) -> Option<f64> {
        match self {
            Map::Grid { off, step_sec } => Some(off + k * step_sec),
            Map::Beat {
                beats,
                start,
                ratio,
                sub,
            } => beats.time(k / sub * ratio).map(|t| t - start),
        }
    }
}

/// Cómo se busca el tempo de cada tramo.
pub(crate) enum Timing {
    /// Sin pulsos detectados: se prueban tempos y fases en el rango (pulsos
    /// por minuto de la plantilla).
    Search((f64, f64)),
    /// Con pulsos detectados: se prueban equivalencias entre el pulso de la
    /// plantilla y el detectado cuyo tempo caiga en el rango.
    Beats(Arc<Beats>, (f64, f64)),
}

/// Equivalencias probadas: un pulso de la plantilla = `r` pulsos detectados
/// (el seguidor puede enganchar la corchea, la negra, la negra con puntillo
/// o el compás).
const RATIOS: [f64; 7] = [1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0, 1.5, 2.0, 3.0];

/// Mejor ajuste de una plantilla en un tramo.
#[derive(Clone)]
pub(crate) struct Fit {
    pub(crate) score: f32,
    pub(crate) pulse: f32,
    pub(crate) coverage: f32,
    /// Ataques acumulados por paso, sin rotar.
    pub(crate) raw: [Vec<f32>; 5],
    /// Puntuación y parecido por capa de cada compás de arranque posible.
    pub(crate) rotations: Vec<(f32, [f32; 5])>,
    pub(crate) cycles: f32,
    pub(crate) map: Map,
}

impl Fit {
    /// Perfil de la capa `l` en coordenadas de la plantilla con la rotación `r`.
    pub(crate) fn aligned(&self, l: usize, r: usize) -> impl Iterator<Item = f32> + '_ {
        let n = self.raw[l].len();
        (0..n).map(move |j| self.raw[l][(j + r) % n])
    }
}

pub(crate) fn centered(v: &[f32]) -> (Vec<f32>, f32) {
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let c: Vec<f32> = v.iter().map(|x| x - mean).collect();
    let norm = c.iter().map(|x| x * x).sum::<f32>().sqrt();
    (c, norm)
}

/// Preferencia suave por un pulso de baile habitual (≈100 por minuto).
fn pulse_prior(pulse: f64) -> f32 {
    (-0.5 * ((pulse / 100.0).ln() / 0.45).powi(2)).exp() as f32
}

/// Mejor tempo y fase de un tramo. Con plantilla, por parecido con ella en
/// cada compás de arranque; sin plantilla (`None`), por la constancia de los
/// golpes de ciclo a ciclo y la fracción que cae en la rejilla (todas las
/// rotaciones puntúan igual y el compás de arranque se decide después).
pub(crate) fn fit_window(
    win: &[Vec<Onset>; 5],
    start: f64,
    seconds: f64,
    g: &Grid,
    tmpl: Option<&[(Vec<f32>, f32); 5]>,
    compared: &[bool; 5],
    timing: &Timing,
) -> Option<Fit> {
    let n_cmp = compared.iter().filter(|c| **c).count();
    if n_cmp == 0 {
        return None;
    }
    // Candidatos (pulso de la plantilla por minuto, correspondencia).
    let mut candidates: Vec<(f64, Map)> = Vec::new();
    match timing {
        Timing::Search(range) => {
            let mut pulse = range.0;
            while pulse <= range.1 {
                let quarter = pulse * g.beat_ticks as f64 / 960.0;
                let step_sec = g.step_ticks as f64 / 960.0 * 60.0 / quarter;
                for ph in 0..PHASES {
                    let off = ph as f64 / PHASES as f64 * step_sec;
                    candidates.push((pulse, Map::Grid { off, step_sec }));
                }
                pulse *= 1.01;
            }
        }
        Timing::Beats(beats, range) => {
            let bpm = beats.bpm();
            for ratio in RATIOS {
                let pulse = bpm / ratio;
                if pulse >= range.0 && pulse <= range.1 {
                    candidates.push((
                        pulse,
                        Map::Beat {
                            beats: beats.clone(),
                            start,
                            ratio,
                            sub: g.sub as f64,
                        },
                    ));
                }
            }
        }
    }
    let mut best: Option<Fit> = None;
    for (pulse, map) in candidates {
        let mut prof: [Vec<f32>; 5] = std::array::from_fn(|_| vec![0.0; g.steps]);
        let mut cnt = vec![vec![0usize; g.steps]; 5];
        let (mut on, mut total) = (0.0f32, 0.0f32);
        for l in 0..5 {
            if !compared[l] {
                continue;
            }
            for &(t, s) in &win[l] {
                let Some(x) = map.pos(t) else { continue };
                total += s;
                let k = x.round();
                if (x - k).abs() <= TOLERANCE {
                    let j = (k as i64).rem_euclid(g.steps as i64) as usize;
                    prof[l][j] += s;
                    cnt[l][j] += 1;
                    on += s;
                }
            }
        }
        if total <= 0.0 {
            continue;
        }
        let coverage = on / total;
        let steps_in = match (map.pos(0.0), map.pos(seconds)) {
            (Some(a), Some(b)) => b - a,
            _ => seconds * pulse / 60.0 * g.sub as f64,
        };
        let n_cycles = (steps_in / g.steps as f64).max(1.0) as f32;
        let Some(tmpl) = tmpl else {
            // Constancia: con el tempo correcto, cada paso tiene golpe en
            // casi todos los ciclos o en casi ninguno (|2p − 1| ≈ 1); con
            // uno equivocado los golpes se reparten (p intermedios).
            let mut steady = [0.0f32; 5];
            let mut used = 0;
            for l in 0..5 {
                if !compared[l] || cnt[l].iter().all(|c| *c == 0) {
                    continue;
                }
                steady[l] = cnt[l]
                    .iter()
                    .map(|&c| (2.0 * (c as f32 / n_cycles).min(1.0) - 1.0).abs())
                    .sum::<f32>()
                    / g.steps as f32;
                used += 1;
            }
            if used == 0 {
                continue;
            }
            // Con un tempo doble la rejilla es más fina y casi todo ataque cae
            // en ella sin perder constancia: se prefiere un pulso de baile
            // habitual. Los tempos lentos ya pierden constancia.
            let score = steady.iter().sum::<f32>() / used as f32 * coverage * pulse_prior(pulse);
            if best.as_ref().is_none_or(|b| score > b.score) {
                best = Some(Fit {
                    score,
                    pulse: pulse as f32,
                    coverage,
                    raw: prof,
                    rotations: vec![(score, steady); g.steps],
                    cycles: n_cycles,
                    map,
                });
            }
            continue;
        };
        let centered_prof: Vec<(Vec<f32>, f32)> = prof.iter().map(|p| centered(p)).collect();
        let mut rotations = Vec::with_capacity(g.steps);
        for r in 0..g.steps {
            let mut rho = [0.0f32; 5];
            for l in 0..5 {
                let (tz, tn) = &tmpl[l];
                let (pz, pn) = &centered_prof[l];
                if !compared[l] || *tn <= 1e-6 || *pn <= 1e-6 {
                    continue;
                }
                let dot: f32 = (0..g.steps).map(|j| tz[j] * pz[(j + r) % g.steps]).sum();
                rho[l] = (dot / (tn * pn)).max(0.0);
            }
            let score = rho.iter().sum::<f32>() / n_cmp as f32 * coverage.sqrt();
            rotations.push((score, rho));
        }
        let score = rotations.iter().map(|r| r.0).fold(0.0f32, f32::max);
        if best.as_ref().is_none_or(|b| score > b.score) {
            best = Some(Fit {
                score,
                pulse: pulse as f32,
                coverage,
                raw: prof,
                rotations,
                cycles: n_cycles,
                map,
            });
        }
    }
    best
}

/// Pulsos de la grabación (si se pueden seguir) con las capas ponderadas: el
/// bombo y el bajo marcan más el pulso.
pub(crate) fn track_beats(audio: &AudioLayers) -> Option<Arc<Beats>> {
    let all = all_layers(audio);
    const WEIGHTS: [f32; 5] = [1.0, 0.5, 0.3, 1.0, 0.7];
    let layers: Vec<(&[Onset], f32)> = all.iter().zip(WEIGHTS).map(|(o, w)| (*o, w)).collect();
    crate::beats::beats(&layers, audio.seconds, (40.0, 240.0)).map(Arc::new)
}

/// Forma de buscar el tempo para un rango de pulsos de la plantilla.
pub(crate) fn timing(beats: &Option<Arc<Beats>>, range: (f64, f64)) -> Timing {
    match beats {
        Some(b) => Timing::Beats(b.clone(), range),
        None => Timing::Search(range),
    }
}

/// Compás de arranque de cada tramo. Varias rotaciones pueden ajustar casi
/// igual (una plantilla simétrica); entre ellas se elige la que concuerda con
/// los tramos ya alineados, empezando por el tramo que mejor ajusta y, en él,
/// por la que pone en el primer pulso los ataques más fuertes, sobre todo de
/// bombo y bajo.
pub(crate) fn consistent_rotations(fits: &[Fit], compared: &[bool; 5]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..fits.len()).collect();
    order.sort_by(|&a, &b| fits[b].score.total_cmp(&fits[a].score));
    let steps = fits.first().map_or(0, |f| f.raw[0].len());
    let mut reference = vec![vec![0.0f32; steps]; 5];
    let mut out = vec![0; fits.len()];
    for (k, &w) in order.iter().enumerate() {
        let f = &fits[w];
        let allowed = (0..steps).filter(|&r| f.rotations[r].0 >= 0.97 * f.score);
        let value = |r: usize| -> f32 {
            (0..5)
                .filter(|&l| compared[l])
                .map(|l| {
                    let a: Vec<f32> = f.aligned(l, r).collect();
                    let max = a.iter().cloned().fold(0.0f32, f32::max);
                    if max <= 0.0 {
                        return 0.0;
                    }
                    if k == 0 {
                        // El primer pulso lo marcan sobre todo el bombo y el bajo.
                        const DOWNBEAT: [f32; 5] = [1.0, 0.3, 0.2, 1.0, 0.5];
                        DOWNBEAT[l] * a[0] / max
                    } else {
                        a.iter().zip(&reference[l]).map(|(x, y)| x / max * y).sum()
                    }
                })
                .sum()
        };
        let r = allowed
            .max_by(|&a, &b| value(a).total_cmp(&value(b)).then(b.cmp(&a)))
            .unwrap_or(0);
        out[w] = r;
        for (l, row) in reference.iter_mut().enumerate() {
            let a: Vec<f32> = f.aligned(l, r).collect();
            let max = a.iter().cloned().fold(0.0f32, f32::max);
            if max > 0.0 {
                for (y, x) in row.iter_mut().zip(a) {
                    *y += x / max;
                }
            }
        }
    }
    out
}

fn pct(x: f32) -> String {
    format!("{} %", (x * 100.0).round() as i32)
}

fn list(v: &[String]) -> String {
    v.join("; ")
}

/// Tramo de la grabación con sus ataques en tiempo relativo a su inicio.
pub(crate) struct Window {
    pub(crate) start: f64,
    pub(crate) len: f64,
    pub(crate) onsets: [Vec<Onset>; 5],
}

/// Las cinco capas en el orden de [`LAYERS`].
pub(crate) fn all_layers<'a>(audio: &AudioLayers<'a>) -> [&'a [Onset]; 5] {
    [
        audio.drums[0],
        audio.drums[1],
        audio.drums[2],
        audio.bass,
        audio.harmony,
    ]
}

/// Tramos de [`WINDOW`] s cada [`HOP`] s con al menos tres ataques.
pub(crate) fn windows(audio: &AudioLayers) -> Vec<Window> {
    let all = all_layers(audio);
    let mut starts = vec![0.0];
    while starts.last().unwrap() + WINDOW < audio.seconds {
        starts.push(starts.last().unwrap() + HOP);
    }
    starts
        .iter()
        .map(|&a| Window {
            start: a,
            len: WINDOW.min(audio.seconds - a).max(0.0),
            onsets: std::array::from_fn(|l| {
                all[l]
                    .iter()
                    .filter(|(t, _)| *t >= a && *t < a + WINDOW)
                    .map(|&(t, s)| (t - a, s))
                    .collect()
            }),
        })
        .filter(|w| w.onsets.iter().map(Vec::len).sum::<usize>() >= 3)
        .collect()
}

/// Compara la grabación con cada plantilla y explica el resultado.
pub fn identify(audio: &AudioLayers, patterns: &[RhythmPattern]) -> Identification {
    identify_with(audio, patterns, &Melodic::default())
}

/// Como [`identify`], comprobando además los rasgos melódicos que la ficha de
/// cada ritmo menciona: cada rasgo incumplido resta una parte de
/// [`MELODIC_WEIGHT`]; un ritmo sin rasgos descritos no cambia.
pub fn identify_with(
    audio: &AudioLayers,
    patterns: &[RhythmPattern],
    melodic: &Melodic,
) -> Identification {
    let all = all_layers(audio);
    // Capa activa: al menos un ataque cada dos segundos.
    let active: [bool; 5] =
        std::array::from_fn(|l| all[l].len() as f64 >= 0.5 * audio.seconds.max(1.0));
    let windows = windows(audio);
    let beats = track_beats(audio);

    let mut candidates = Vec::new();
    for p in patterns {
        let g = grid(p);
        let tv = template(p, &g);
        let in_pattern: [bool; 5] = std::array::from_fn(|l| tv[l].iter().any(|x| *x > 0.0));
        let compared: [bool; 5] = std::array::from_fn(|l| in_pattern[l] || active[l]);
        let tmpl: [(Vec<f32>, f32); 5] = std::array::from_fn(|l| centered(&tv[l]));
        // Rango de pulsos: el de la descripción del ritmo si lo da (en negras).
        let genre = p.genre_id.as_deref().and_then(crate::genres::genre);
        let per_quarter = g.beat_ticks as f64 / 960.0;
        let range = match genre.and_then(|g| g.tempo) {
            Some((lo, hi)) => (
                lo as f64 * 0.92 / per_quarter,
                hi as f64 * 1.08 / per_quarter,
            ),
            None => (40.0, 240.0),
        };
        let fits: Vec<Fit> = windows
            .iter()
            .filter_map(|w| {
                fit_window(
                    &w.onsets,
                    w.start,
                    w.len,
                    &g,
                    Some(&tmpl),
                    &compared,
                    &timing(&beats, range),
                )
            })
            .collect();
        let rot = consistent_rotations(&fits, &compared);
        let n = fits.len().max(1) as f32;
        let score = fits.iter().map(|f| f.score).sum::<f32>() / n;
        let coverage = fits.iter().map(|f| f.coverage).sum::<f32>() / n;
        let mut pulses: Vec<f32> = fits.iter().map(|f| f.pulse).collect();
        pulses.sort_by(f32::total_cmp);
        let pulse = pulses.get(pulses.len() / 2).copied().unwrap_or(0.0);
        let mut layers = Vec::new();
        let mut explanation = vec![format!(
            "{} · {} ({}/{}): coincidencia {}.",
            if p.genre.is_empty() {
                "Sin ritmo"
            } else {
                &p.genre
            },
            p.name,
            p.meter.numerator,
            p.meter.denominator,
            pct(score)
        )];
        if !fits.is_empty() {
            explanation.push(format!(
                "Mejor ajuste a ≈{} {} por minuto; el {} de los ataques cae en la rejilla de la plantilla.",
                pulse.round() as i32,
                pulse_name(p, &g),
                pct(coverage)
            ));
        }
        if let Some((lo, hi)) = genre.and_then(|g| g.tempo) {
            explanation.push(format!(
                "Tu descripción de «{}» indica ≈{lo}–{hi} negras por minuto: solo se buscó en ese rango.",
                genre.map_or("", |g| g.name)
            ));
        }
        for l in 0..5 {
            if !compared[l] {
                continue;
            }
            let rho = fits
                .iter()
                .zip(&rot)
                .map(|(f, &r)| f.rotations[r].1[l])
                .sum::<f32>()
                / n;
            // Perfil medio por ciclo, normalizado a su máximo.
            let mut prof = vec![0.0f32; g.steps];
            for (f, &r) in fits.iter().zip(&rot) {
                for (j, x) in f.aligned(l, r).enumerate() {
                    prof[j] += x / f.cycles;
                }
            }
            let max = prof.iter().cloned().fold(0.0f32, f32::max);
            let rel: Vec<f32> = prof
                .iter()
                .map(|x| if max > 0.0 { x / max } else { 0.0 })
                .collect();
            let mut m = LayerMatch {
                layer: LAYERS[l].into(),
                score: rho,
                matched: Vec::new(),
                missing: Vec::new(),
                extra: Vec::new(),
                in_pattern: in_pattern[l],
                in_audio: active[l],
            };
            for s in 0..g.steps {
                let hit = tv[l][s] > 0.0;
                if hit && rel[s] >= 0.5 {
                    m.matched.push(step_name(&g, s));
                } else if hit && rel[s] < 0.25 {
                    m.missing.push(step_name(&g, s));
                } else if !hit && rel[s] >= 0.6 {
                    m.extra.push(step_name(&g, s));
                }
            }
            let line = match (in_pattern[l], active[l]) {
                (true, false) => format!(
                    "{}: la plantilla lo tiene, pero en la grabación casi no se detecta.",
                    LAYERS[l]
                ),
                (false, _) => format!(
                    "{}: la grabación lo tiene y la plantilla no (cuenta como diferencia).",
                    LAYERS[l]
                ),
                (true, true) => {
                    let mut s = format!("{}: {}.", LAYERS[l], pct(rho));
                    if !m.matched.is_empty() {
                        s += &format!(" Coinciden: {}.", list(&m.matched));
                    }
                    if !m.missing.is_empty() {
                        s += &format!(" En la plantilla pero no se oye: {}.", list(&m.missing));
                    }
                    if !m.extra.is_empty() {
                        s += &format!(" Se oye y la plantilla no lo tiene: {}.", list(&m.extra));
                    }
                    s
                }
            };
            explanation.push(line);
            layers.push(m);
        }
        let traits = genre.map_or(&[][..], |g| g.melodic);
        let checks: Vec<crate::melodic::TraitCheck> = match melodic.melody {
            Some(f) => traits
                .iter()
                .filter_map(|t| crate::melodic::check(*t, f, melodic.key))
                .collect(),
            None => Vec::new(),
        };
        let rhythm_score = score;
        let mut score = score;
        if !checks.is_empty() {
            let failed = checks.iter().filter(|c| !c.ok).count();
            score *= 1.0 - MELODIC_WEIGHT * failed as f32 / checks.len() as f32;
            explanation.push(format!(
                "Melodía según tu descripción del ritmo: {} de {} rasgos se cumplen{}.",
                checks.len() - failed,
                checks.len(),
                if failed > 0 {
                    format!(" (ritmo {} → total {})", pct(rhythm_score), pct(score))
                } else {
                    String::new()
                }
            ));
            explanation.extend(checks.iter().map(|c| c.explanation.clone()));
        } else if !traits.is_empty() {
            explanation.push(
                "Tu descripción de este ritmo menciona rasgos de la melodía, pero no se pudo medir la melodía."
                    .into(),
            );
        }
        if !p.validated {
            explanation.push("La plantilla no está validada por un músico.".into());
        }
        candidates.push(Candidate {
            pattern_id: p.id,
            name: p.name.clone(),
            genre: p.genre.clone(),
            genre_id: p.genre_id.clone(),
            meter: (p.meter.numerator, p.meter.denominator),
            validated: p.validated,
            score,
            pulse_bpm: pulse,
            coverage,
            layers,
            melodic: checks,
            rhythm_score,
            explanation,
        });
    }
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    let summary = summarize(&candidates, windows.len(), audio.seconds);
    Identification {
        candidates,
        summary,
        windows: windows.len(),
    }
}

fn genre_key(c: &Candidate) -> String {
    c.genre_id
        .clone()
        .unwrap_or_else(|| c.genre.trim().to_lowercase())
}

fn label(c: &Candidate) -> String {
    if c.genre.is_empty() {
        format!("«{}»", c.name)
    } else {
        format!("{} («{}»)", c.genre, c.name)
    }
}

fn summarize(c: &[Candidate], windows: usize, seconds: f64) -> Vec<String> {
    let mut out = vec![format!(
        "Se compararon {} plantilla(s) con {} tramo(s) de hasta {} s de la grabación ({} s analizados).",
        c.len(),
        windows,
        WINDOW as u32,
        seconds.round() as u32
    )];
    let Some(best) = c.first() else {
        return out;
    };
    out.push(format!(
        "Lo más parecido: {} con {}.",
        label(best),
        pct(best.score)
    ));
    if best.score < 0.45 {
        out.push(
            "Ninguna plantilla coincide bien: puede ser un ritmo que no tiene plantilla en tu biblioteca, o una grabación con el tempo muy libre."
                .into(),
        );
    }
    if let Some(second) = c.iter().find(|x| genre_key(x) != genre_key(best)) {
        let gap = best.score - second.score;
        // Capa que más los separa.
        let diff = best
            .layers
            .iter()
            .map(|a| {
                let b = second.layers.iter().find(|b| b.layer == a.layer);
                (a.layer.clone(), a.score, b.map_or(0.0, |b| b.score))
            })
            .chain(
                second
                    .layers
                    .iter()
                    .filter(|b| !best.layers.iter().any(|a| a.layer == b.layer))
                    .map(|b| (b.layer.clone(), 0.0, b.score)),
            )
            .max_by(|x, y| (x.1 - x.2).abs().total_cmp(&(y.1 - y.2).abs()));
        let mut s = if gap < 0.1 {
            format!(
                "{} y {} quedan muy cerca ({} y {}): son ritmos parecidos para esta grabación.",
                label(best),
                label(second),
                pct(best.score),
                pct(second.score)
            )
        } else {
            format!("Le sigue {} con {}.", label(second), pct(second.score))
        };
        if let Some((layer, a, b)) = diff {
            s += &format!(
                " Lo que más los separa es {}: {} frente a {}.",
                layer.to_lowercase(),
                pct(a),
                pct(b)
            );
        }
        if best.meter != second.meter {
            s += &format!(
                " Además el compás: {}/{} frente a {}/{}.",
                best.meter.0, best.meter.1, second.meter.0, second.meter.1
            );
        }
        out.push(s);
    }
    let covered: Vec<String> = c.iter().filter_map(|x| x.genre_id.clone()).collect();
    let missing: Vec<&str> = crate::genres::GENRES
        .iter()
        .filter(|g| !covered.iter().any(|id| id == g.id))
        .map(|g| g.name)
        .collect();
    if !missing.is_empty() {
        out.push(format!(
            "Sin plantilla, no se pueden reconocer: {}.",
            missing.join(", ")
        ));
    }
    out.push(
        "Es una comparación de patrones rítmicos con tus plantillas, no un modelo entrenado: sirve para orientarte; la última palabra es del músico."
            .into(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChordHit, DrumHit};
    use accordo_domain::TimeSignature;

    fn pattern(
        genre: &str,
        num: u8,
        den: u8,
        kicks: &[u32],
        snares: &[u32],
        chords: &[u32],
    ) -> RhythmPattern {
        let mut p = RhythmPattern::new("Base", genre, TimeSignature::new(num, den).unwrap(), 1);
        p.percussion = kicks
            .iter()
            .map(|&at| DrumHit {
                at,
                dur: 240,
                key: 36,
                velocity: 100,
            })
            .chain(snares.iter().map(|&at| DrumHit {
                at,
                dur: 240,
                key: 38,
                velocity: 90,
            }))
            .collect();
        p.harmony = chords
            .iter()
            .map(|&at| ChordHit {
                at,
                dur: 480,
                velocity: 80,
            })
            .collect();
        p
    }

    /// Ataques de `bars` compases a `bpm` negras con tempo que oscila ±`wobble`.
    fn render(p: &RhythmPattern, bpm: f64, bars: usize, wobble: f64) -> [Vec<Onset>; 5] {
        let mut out: [Vec<Onset>; 5] = Default::default();
        let bar_ticks = p.bar_ticks() as f64;
        let mut t0 = 0.37;
        for b in 0..bars {
            let tempo = bpm * (1.0 + wobble * ((b as f64) * 0.7).sin());
            let tick_sec = 60.0 / tempo / 960.0;
            for h in &p.percussion {
                out[drum_band(h.key)].push((t0 + h.at as f64 * tick_sec, 0.8));
            }
            for h in &p.harmony {
                out[4].push((t0 + h.at as f64 * tick_sec, 0.6));
            }
            t0 += bar_ticks * tick_sec;
        }
        for v in &mut out {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        out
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
    fn similar_ternary_rhythms_are_told_apart_and_explained() {
        // 3/4 «tipo pasillo»: bombo en 1, caja en 2 y 3; 6/8: bombo en 1, caja en 4;
        // 2/4: bombo en 1, caja en 2.
        let waltz = pattern("Pasillo", 3, 4, &[0], &[960, 1920], &[960, 1920]);
        let six = pattern(
            "Bambuco sureño (son sureño)",
            6,
            8,
            &[0],
            &[1440],
            &[0, 960, 1440],
        );
        let two = pattern("Pasacalle", 2, 4, &[0], &[960], &[480, 1440]);
        let song = render(&waltz, 150.0, 30, 0.02);
        let r = identify(
            &layers(&song, 36.0),
            &[six.clone(), two.clone(), waltz.clone()],
        );
        assert_eq!(r.candidates[0].pattern_id, waltz.id, "{:#?}", r.summary);
        let best = &r.candidates[0];
        assert!(best.score > 0.8, "{}", best.score);
        assert!((best.pulse_bpm - 150.0).abs() < 6.0, "{}", best.pulse_bpm);
        assert!(best.score - r.candidates[1].score > 0.1);
        let kick = best.layers.iter().find(|l| l.layer == "Bombo").unwrap();
        assert_eq!(kick.matched, vec!["pulso 1"]);
        assert!(kick.missing.is_empty() && kick.extra.is_empty());
        assert!(r.summary[1].contains("Pasillo"), "{:?}", r.summary);
        assert!(
            r.summary
                .iter()
                .any(|s| s.contains("Lo que más los separa")),
            "{:?}",
            r.summary
        );
        assert!(
            r.summary
                .iter()
                .any(|s| s.contains("Sin plantilla") && s.contains("Albazo"))
        );
        // Y al revés: una grabación en 6/8 se reconoce como 6/8.
        let song = render(&six, 140.0, 30, 0.02);
        let r = identify(&layers(&song, 40.0), &[waltz.clone(), two, six.clone()]);
        assert_eq!(r.candidates[0].pattern_id, six.id, "{:#?}", r.summary);
        assert!(r.candidates[0].explanation[1].contains("negras con puntillo"));
    }

    #[test]
    fn missing_and_extra_hits_are_named() {
        let base = pattern("Cumbia", 2, 4, &[0, 960], &[480, 1440], &[]);
        // La grabación no tiene el bombo del pulso 2 y añade caja en la 2.ª semicorchea.
        let mut heard = base.clone();
        heard.percussion.retain(|h| !(h.key == 36 && h.at == 960));
        heard.percussion.push(DrumHit {
            at: 240,
            dur: 120,
            key: 38,
            velocity: 90,
        });
        let song = render(&heard, 100.0, 24, 0.0);
        let r = identify(&layers(&song, 30.0), &[base]);
        let c = &r.candidates[0];
        let kick = c.layers.iter().find(|l| l.layer == "Bombo").unwrap();
        assert_eq!(kick.missing, vec!["pulso 2"]);
        let snare = c.layers.iter().find(|l| l.layer == "Caja").unwrap();
        assert!(
            snare
                .extra
                .contains(&"pulso 1, 2.ª semicorchea".to_string()),
            "{snare:?}"
        );
        assert!(
            c.explanation
                .iter()
                .any(|e| e.contains("La plantilla no está validada"))
        );
    }

    #[test]
    fn layers_only_on_one_side_count_as_differences() {
        // Plantilla sin percusión frente a una grabación con batería.
        let drums = pattern(
            "Tribal (tribal guarachero / andino)",
            4,
            4,
            &[0, 960, 1920, 2880],
            &[960, 2880],
            &[],
        );
        let chords_only = pattern("Pasacalle", 2, 4, &[], &[], &[0, 480, 960, 1440]);
        let song = render(&drums, 128.0, 24, 0.0);
        let r = identify(&layers(&song, 45.0), &[chords_only.clone(), drums.clone()]);
        assert_eq!(r.candidates[0].pattern_id, drums.id);
        let other = r
            .candidates
            .iter()
            .find(|c| c.pattern_id == chords_only.id)
            .unwrap();
        assert!(
            other
                .explanation
                .iter()
                .any(|e| e.starts_with("Bombo: la grabación lo tiene"))
        );
        assert!(
            other
                .explanation
                .iter()
                .any(|e| e.starts_with("Acorde: la plantilla lo tiene"))
        );
        // El tribal tiene tempo en su ficha: se busca solo en ese rango.
        let tribal = &r.candidates[0];
        assert!(tribal.explanation.iter().any(|e| e.contains("126–130")));
        assert!((tribal.pulse_bpm - 128.0).abs() < 4.0);
    }

    #[test]
    fn robust_to_jitter_spurious_and_lost_hits() {
        let waltz = pattern("Pasillo", 3, 4, &[0], &[960, 1920], &[960, 1920]);
        let six = pattern(
            "Bambuco sureño (son sureño)",
            6,
            8,
            &[0],
            &[1440],
            &[0, 960, 1440],
        );
        let two = pattern("Pasacalle", 2, 4, &[0], &[960], &[480, 1440]);
        for (truth, bpm) in [(&waltz, 160.0), (&six, 120.0)] {
            let mut song = render(truth, bpm, 40, 0.03);
            let mut seed = 7u32;
            let mut rnd = move || {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 8) as f64 / (1u32 << 24) as f64
            };
            let end = song.iter().flatten().map(|o| o.0).fold(0.0, f64::max);
            for layer in song.iter_mut() {
                // Golpes perdidos (10 %) y desplazados ±15 ms.
                layer.retain(|_| rnd() > 0.1);
                for o in layer.iter_mut() {
                    o.0 += (rnd() - 0.5) * 0.03;
                    o.1 *= 0.6 + 0.4 * rnd() as f32;
                }
                // Ataques espurios (25 %) en cualquier parte.
                let extra = layer.len() / 4;
                for _ in 0..extra {
                    layer.push((rnd() * end, 0.4 * rnd() as f32));
                }
                layer.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            let r = identify(
                &layers(&song, end),
                &[waltz.clone(), six.clone(), two.clone()],
            );
            assert_eq!(
                r.candidates[0].pattern_id,
                truth.id,
                "{:#?}",
                r.candidates
                    .iter()
                    .map(|c| (&c.genre, c.score))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn no_patterns_or_no_onsets() {
        let r = identify(&layers(&Default::default(), 10.0), &[]);
        assert!(r.candidates.is_empty());
        assert_eq!(r.summary.len(), 1);
        let p = pattern("Cumbia", 2, 4, &[0], &[], &[]);
        let r = identify(&layers(&Default::default(), 10.0), &[p]);
        assert_eq!(r.windows, 0);
        assert_eq!(r.candidates[0].score, 0.0);
    }

    #[test]
    fn step_names() {
        let g = grid(&pattern("x", 6, 8, &[], &[], &[]));
        assert_eq!(step_name(&g, 0), "pulso 1");
        assert_eq!(step_name(&g, 2), "pulso 1, 2.ª corchea");
        assert_eq!(step_name(&g, 7), "pulso 2, 2.ª semicorchea");
        let mut p = pattern("x", 2, 4, &[], &[], &[]);
        p.bars = 2;
        let g = grid(&p);
        assert_eq!(step_name(&g, 2), "compás 1, pulso 1, contratiempo");
        assert_eq!(step_name(&g, 12), "compás 2, pulso 2");
    }
}
