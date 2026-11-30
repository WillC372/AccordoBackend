//! Armonización algorítmica de una melodía y generación de acompañamiento.
//!
//! No es un modelo de IA: elige, por segmento (compás o medio compás), una
//! tríada diatónica de la tonalidad vigente maximizando (a) cuántas notas de
//! la melodía son notas del acorde, ponderadas por duración y por caer en el
//! inicio del segmento, y (b) la preferencia por progresiones funcionales
//! habituales (V→I, ii→V, IV→V…), con cadencia final en la tónica. El camino
//! óptimo se calcula con Viterbi. Es una sugerencia de partida: no conoce
//! acordes con séptima, dominantes secundarias, modulaciones dentro del
//! segmento ni estilos concretos, y el usuario puede cambiar cada acorde.

use accordo_domain::{KeySignature, MeterMap, NoteEvent, PPQ, Part, SpelledPitch, Step, Tick};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Major,
    Minor,
    Diminished,
}

/// Acorde de un segmento.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChordChoice {
    pub start: Tick,
    pub end: Tick,
    /// Grado (0 = I … 6 = VII) en la tonalidad vigente al inicio.
    pub degree: u8,
    pub root: SpelledPitch,
    pub quality: Quality,
    /// Cifrado romano («V», «ii», «vii°»).
    pub roman: String,
}

const MAJOR_SCALE: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Menor armónica para V y vii°; III y VI de la menor natural.
const MINOR_SCALE: [u8; 7] = [0, 2, 3, 5, 7, 8, 11];
const MAJOR_QUALITIES: [Quality; 7] = [
    Quality::Major,
    Quality::Minor,
    Quality::Minor,
    Quality::Major,
    Quality::Major,
    Quality::Minor,
    Quality::Diminished,
];
const MINOR_QUALITIES: [Quality; 7] = [
    Quality::Minor,
    Quality::Diminished,
    Quality::Major,
    Quality::Minor,
    Quality::Major,
    Quality::Major,
    Quality::Diminished,
];
const ROMAN: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];

fn step_semitone(step: Step) -> i32 {
    [0, 2, 4, 5, 7, 9, 11][step as usize]
}

fn tonic_pc(key: KeySignature) -> u8 {
    let (step, alter) = key.tonic();
    (step_semitone(step) + alter as i32).rem_euclid(12) as u8
}

fn minor(key: KeySignature) -> bool {
    key.mode.is_minor_type()
}

/// Clases de altura (raíz, tercera, quinta) y calidad del grado `d`.
pub fn triad(key: KeySignature, d: u8) -> ([u8; 3], Quality) {
    let (scale, qualities) = if minor(key) {
        (MINOR_SCALE, MINOR_QUALITIES)
    } else {
        (MAJOR_SCALE, MAJOR_QUALITIES)
    };
    let t = tonic_pc(key);
    let q = qualities[d as usize];
    let root = (t + scale[d as usize]) % 12;
    let third = (root + if q == Quality::Major { 4 } else { 3 }) % 12;
    let fifth = (root + if q == Quality::Diminished { 6 } else { 7 }) % 12;
    ([root, third, fifth], q)
}

pub fn chord_choice(key: KeySignature, d: u8, start: Tick, end: Tick) -> ChordChoice {
    let ([root, ..], q) = triad(key, d);
    let base = ROMAN[d as usize];
    let roman = match q {
        Quality::Major => base.to_owned(),
        Quality::Minor => base.to_lowercase(),
        Quality::Diminished => format!("{}°", base.to_lowercase()),
    };
    ChordChoice {
        start,
        end,
        degree: d,
        root: SpelledPitch::spell_midi(48 + root, key),
        quality: q,
        roman,
    }
}

/// Preferencia de la progresión de `a` a `b` (grados 0..6).
fn transition(a: u8, b: u8) -> f64 {
    match (a, b) {
        _ if a == b => 0.2,
        (4, 0) | (6, 0) | (1, 4) | (3, 4) => 1.0,
        (3, 0) | (0, 3) | (0, 4) | (0, 5) | (5, 1) | (5, 3) | (2, 5) | (0, 1) | (3, 1) | (1, 6) => {
            0.6
        }
        (4, 5) => 0.4, // cadencia rota
        (4, 3) | (4, 1) => -1.0,
        (6, _) => -0.5,
        _ => 0.0,
    }
}

/// Segmentos de armonización: compases completos o mitades (si el numerador es par).
pub fn segments(meter: &MeterMap, end: u64, per_bar: u8) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut bar = 0u32;
    loop {
        let s = meter.bar_start(bar).0;
        if s >= end {
            break;
        }
        let e = meter.bar_start(bar + 1).0;
        let sig = meter.signature_at_bar(bar);
        if per_bar >= 2 && sig.numerator % 2 == 0 {
            let mid = s + (e - s) / 2;
            out.push((s, mid));
            out.push((mid, e));
        } else {
            out.push((s, e));
        }
        bar += 1;
    }
    out
}

/// Sugiere un acorde por segmento para la melodía de `part`.
pub fn harmonize(
    part: &Part,
    keys: &accordo_domain::KeyMap,
    meter: &MeterMap,
    per_bar: u8,
) -> Vec<ChordChoice> {
    let end = part
        .notes
        .iter()
        .map(|n| n.start.0 + n.duration.0)
        .max()
        .unwrap_or(0);
    let segs = segments(meter, end, per_bar);
    if segs.is_empty() {
        return Vec::new();
    }
    // Ajuste de cada grado a cada segmento.
    let fit: Vec<[f64; 7]> = segs
        .iter()
        .map(|&(s, e)| {
            let key = keys.key_at(Tick(s));
            let mut f = [0.0; 7];
            for (d, fd) in f.iter_mut().enumerate() {
                let (tones, _) = triad(key, d as u8);
                *fd = segment_fit(&part.notes, s, e, &tones);
            }
            f
        })
        .collect();
    let last_with_notes = segs
        .iter()
        .rposition(|&(s, e)| {
            part.notes
                .iter()
                .any(|n| n.start.0 < e && n.start.0 + n.duration.0 > s)
        })
        .unwrap_or(segs.len() - 1);

    // Viterbi.
    let n = segs.len();
    let mut score = vec![[f64::NEG_INFINITY; 7]; n];
    let mut back = vec![[0u8; 7]; n];
    for d in 0..7 {
        score[0][d] = fit[0][d] + if d == 0 { 0.5 } else { 0.0 };
    }
    for i in 1..n {
        for b in 0..7 {
            let mut best = (f64::NEG_INFINITY, 0u8);
            for (a, prev) in score[i - 1].iter().enumerate() {
                let v = prev + 0.8 * transition(a as u8, b as u8);
                if v > best.0 {
                    best = (v, a as u8);
                }
            }
            let cadence = match i {
                _ if i == last_with_notes && b == 0 => 1.5,
                _ if i + 1 == last_with_notes && b == 4 => 0.5,
                _ => 0.0,
            };
            score[i][b] = best.0 + fit[i][b] + cadence;
            back[i][b] = best.1;
        }
    }
    let mut d = (0..7)
        .max_by(|&a, &b| score[n - 1][a].total_cmp(&score[n - 1][b]))
        .unwrap_or(0) as u8;
    let mut path = vec![0u8; n];
    for i in (0..n).rev() {
        path[i] = d;
        d = back[i][d as usize];
    }
    segs.iter()
        .zip(path)
        .map(|(&(s, e), d)| chord_choice(keys.key_at(Tick(s)), d, Tick(s), Tick(e)))
        .collect()
}

fn segment_fit(notes: &[NoteEvent], s: u64, e: u64, tones: &[u8; 3]) -> f64 {
    let mut f = 0.0;
    for n in notes {
        let (ns, ne) = (n.start.0, n.start.0 + n.duration.0);
        let overlap = ne.min(e).saturating_sub(ns.max(s));
        if overlap == 0 {
            continue;
        }
        let mut w = overlap as f64 / PPQ as f64;
        if ns == s {
            w *= 1.5;
        }
        let pc = n.pitch.midi() % 12;
        f += if tones.contains(&pc) { w } else { -0.6 * w };
    }
    f
}

/// Estilo del acompañamiento generado.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Bajo y acorde sostenidos durante todo el segmento.
    Sustained,
    /// Bajo en el primer pulso y acorde en los demás.
    BassChord,
    /// Arpegio en corcheas (raíz, quinta, tercera, quinta…).
    Arpeggio,
}

/// Genera las notas del acompañamiento dentro de `[low, high]` (MIDI) con
/// conducción de voces simple (cada acorde, en la inversión más cercana al
/// anterior). `two_staves`: el bajo va al pentagrama inferior.
pub fn accompaniment(
    chords: &[ChordChoice],
    keys: &accordo_domain::KeyMap,
    meter: &MeterMap,
    style: Style,
    low: u8,
    high: u8,
    two_staves: bool,
) -> Vec<NoteEvent> {
    let mut out = Vec::new();
    // Centro del acorde: Do4 si cabe; si no, el centro del registro.
    let center = if (low as i32 + 7..=high as i32 - 7).contains(&60) {
        60.0
    } else {
        (low as f64 + high as f64) / 2.0
    };
    let mut prev: Option<f64> = None;
    for c in chords {
        let key = keys.key_at(c.start);
        let (tones, _) = triad(key, c.degree);
        let voicing = closest_voicing(&tones, prev.unwrap_or(center), low, high);
        prev = Some(voicing.iter().map(|&m| m as f64).sum::<f64>() / 3.0);
        let bass = fit_range(tones[0] as i32 + 36, low, high);
        let bar = meter.to_bar_beat(c.start).bar.saturating_sub(1);
        let beat = meter.signature_at_bar(bar).beat_ticks();
        let (s, e) = (c.start.0, c.end.0);
        let push = |start: u64, dur: u64, midi: u8, is_bass: bool, out: &mut Vec<NoteEvent>| {
            let dur = dur.min(e - start);
            if dur == 0 {
                return;
            }
            if let Ok(mut n) =
                NoteEvent::new(Tick(start), Tick(dur), SpelledPitch::spell_midi(midi, key))
            {
                n.velocity = if is_bass { 72 } else { 60 };
                n.staff = u8::from(two_staves && (is_bass || midi < 60));
                out.push(n);
            }
        };
        match style {
            Style::Sustained => {
                if let Some(b) = bass {
                    push(s, e - s, b, true, &mut out);
                }
                for &m in &voicing {
                    push(s, e - s, m, false, &mut out);
                }
            }
            Style::BassChord => {
                let mut t = s;
                let mut first = true;
                while t < e {
                    if first {
                        if let Some(b) = bass {
                            push(t, beat, b, true, &mut out);
                        }
                    } else {
                        for &m in &voicing {
                            push(t, beat, m, false, &mut out);
                        }
                    }
                    first = false;
                    t += beat;
                }
            }
            Style::Arpeggio => {
                let eighth = PPQ as u64 / 2;
                let pattern = [voicing[0], voicing[2], voicing[1], voicing[2]];
                let mut t = s;
                let mut i = 0;
                if let Some(b) = bass {
                    push(s, e - s, b, true, &mut out);
                }
                while t < e {
                    push(t, eighth, pattern[i % 4], false, &mut out);
                    t += eighth;
                    i += 1;
                }
            }
        }
    }
    out
}

/// La octava de `pc` más cercana a `low` que cabe en el registro.
fn fit_range(midi: i32, low: u8, high: u8) -> Option<u8> {
    let mut m = midi;
    while m < low as i32 {
        m += 12;
    }
    while m > high as i32 {
        m -= 12;
    }
    (m >= low as i32 && m <= 127).then_some(m as u8)
}

/// Inversión cerrada (dentro de una octava) cuyo centro está más cerca de `target`.
pub fn closest_voicing(tones: &[u8; 3], target: f64, low: u8, high: u8) -> [u8; 3] {
    let mut best: Option<([u8; 3], f64)> = None;
    for inv in 0..3 {
        for oct in 2..7 {
            let base = tones[inv] as i32 + 12 * oct;
            let a = base;
            let mut b = tones[(inv + 1) % 3] as i32 + 12 * oct;
            while b <= a {
                b += 12;
            }
            let mut c = tones[(inv + 2) % 3] as i32 + 12 * oct;
            while c <= b {
                c += 12;
            }
            if a < low as i32 || c > high as i32 {
                continue;
            }
            let dist = ((a + b + c) as f64 / 3.0 - target).abs();
            if best.is_none_or(|(_, d)| dist < d) {
                best = Some(([a as u8, b as u8, c as u8], dist));
            }
        }
    }
    best.map(|b| b.0).unwrap_or_else(|| {
        let t = (target.round() as i32).clamp(0, 115) as u8;
        [t, t + 4, t + 7]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use accordo_domain::{KeyChange, KeyMap, Mode, TimeSignature, instruments};

    fn melody(notes: &[(u64, u64, u8)]) -> Part {
        let mut p = instruments::instrument("strings.violin")
            .unwrap()
            .new_part();
        let key = KeySignature::new(0, Mode::Major).unwrap();
        for &(s, d, m) in notes {
            p.insert_note(
                NoteEvent::new(Tick(s), Tick(d), SpelledPitch::spell_midi(m, key)).unwrap(),
            );
        }
        p
    }

    fn maps(fifths: i8, mode: Mode) -> (KeyMap, MeterMap) {
        (
            KeyMap::new(KeySignature::new(fifths, mode).unwrap()),
            MeterMap::new(TimeSignature::new(4, 4).unwrap()),
        )
    }

    #[test]
    fn triads_in_major_and_minor() {
        let c = KeySignature::new(0, Mode::Major).unwrap();
        assert_eq!(triad(c, 4), ([7, 11, 2], Quality::Major)); // Sol mayor
        assert_eq!(triad(c, 6), ([11, 2, 5], Quality::Diminished));
        let a = KeySignature::new(0, Mode::Minor).unwrap();
        assert_eq!(triad(a, 0), ([9, 0, 4], Quality::Minor));
        assert_eq!(triad(a, 4), ([4, 8, 11], Quality::Major)); // Mi mayor (sensible)
        assert_eq!(chord_choice(a, 6, Tick(0), Tick(1)).roman, "vii°");
        assert_eq!(chord_choice(c, 4, Tick(0), Tick(1)).root.to_string(), "G3");
    }

    #[test]
    fn harmonizes_a_simple_cadential_melody() {
        // Do mayor: c.1 Do-Mi-Sol-Mi (I), c.2 Fa-La-Do-La (IV), c.3 Re-Fa-Si-Re (V), c.4 Do (I).
        let q = 960;
        let bars: [[u8; 4]; 3] = [[60, 64, 67, 64], [65, 69, 72, 69], [62, 67, 71, 74]];
        let mut notes = Vec::new();
        for (b, bar) in bars.iter().enumerate() {
            for (i, &m) in bar.iter().enumerate() {
                notes.push(((b * 4 + i) as u64 * q, q, m));
            }
        }
        notes.push((12 * q, 4 * q, 72));
        let (keys, meter) = maps(0, Mode::Major);
        let chords = harmonize(&melody(&notes), &keys, &meter, 1);
        let romans: Vec<&str> = chords.iter().map(|c| c.roman.as_str()).collect();
        assert_eq!(romans, ["I", "IV", "V", "I"]);
        assert_eq!(chords[1].start, Tick(3840));
    }

    #[test]
    fn minor_key_uses_major_dominant() {
        // La menor: c.1 La-Do-Mi, c.2 Sol♯-Si-Mi, c.3 La.
        let q = 960;
        let notes = [
            (0, 2 * q, 69u8),
            (2 * q, 2 * q, 72),
            (4 * q, 2 * q, 68),
            (6 * q, 2 * q, 71),
            (8 * q, 4 * q, 69),
        ];
        let (keys, meter) = maps(0, Mode::Minor);
        let chords = harmonize(&melody(&notes), &keys, &meter, 1);
        let romans: Vec<&str> = chords.iter().map(|c| c.roman.as_str()).collect();
        assert_eq!(romans, ["i", "V", "i"]);
    }

    #[test]
    fn accompaniment_styles_stay_in_range() {
        let (keys, meter) = maps(0, Mode::Major);
        let c = KeySignature::new(0, Mode::Major).unwrap();
        let chords = vec![
            chord_choice(c, 0, Tick(0), Tick(3840)),
            chord_choice(c, 4, Tick(3840), Tick(7680)),
        ];
        let s = accompaniment(&chords, &keys, &meter, Style::Sustained, 21, 108, true);
        // Bajo + tríada por acorde, en el pentagrama correcto.
        assert_eq!(s.len(), 8);
        assert!(s.iter().all(|n| n.duration.0 == 3840));
        assert_eq!(s[0].pitch.midi(), 36); // Do2 en el bajo
        assert_eq!(s[0].staff, 1);
        // Conducción de voces: el centro de Sol mayor queda cerca del de Do mayor.
        let center = |v: &[NoteEvent]| v.iter().map(|n| n.pitch.midi() as f64).sum::<f64>() / 3.0;
        assert!((center(&s[1..4]) - center(&s[5..8])).abs() <= 4.0);
        let bc = accompaniment(&chords, &keys, &meter, Style::BassChord, 21, 108, true);
        assert_eq!(bc.len(), 2 * (1 + 3 * 3));
        let arp = accompaniment(&chords, &keys, &meter, Style::Arpeggio, 40, 84, false);
        assert_eq!(arp.len(), 2 * (1 + 8));
        assert!(
            arp.iter()
                .all(|n| (40..=84).contains(&n.pitch.midi()) && n.staff == 0)
        );
        // Instrumento agudo (quena): todo dentro de su registro.
        let q = accompaniment(&chords, &keys, &meter, Style::Arpeggio, 67, 98, false);
        assert!(
            q.iter().all(|n| (67..=98).contains(&n.pitch.midi())),
            "{q:?}"
        );
    }

    #[test]
    fn key_changes_are_followed() {
        let (mut keys, meter) = maps(0, Mode::Major);
        keys.set(KeyChange {
            at: Tick(3840),
            key: KeySignature::new(1, Mode::Major).unwrap(),
            confidence: None,
        });
        // c.2 en Sol mayor: Sol-Si-Re → I de Sol.
        let notes = [
            (0, 3840, 60u8),
            (3840, 1280, 67),
            (5120, 1280, 71),
            (6400, 1280, 74),
        ];
        let chords = harmonize(&melody(&notes), &keys, &meter, 1);
        assert_eq!(chords[1].roman, "I");
        assert_eq!(chords[1].root.to_string(), "G3");
    }
}
