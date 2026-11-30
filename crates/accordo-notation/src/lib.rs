//! Conversión de una parte musical a MEI 5 para grabarla con Verovio.
//!
//! El modelo guarda notas con inicio y duración en tics, en altura de
//! concierto. Aquí se convierten a notación legible:
//! - división en compases según el mapa de compases;
//! - descomposición de duraciones en figuras (con puntillo cuando el pulso lo permite) y ligaduras;
//! - silencios para los huecos; compases vacíos como silencio de compás;
//! - acordes (mismo inicio y duración) y voces (capas) para notas superpuestas;
//! - alteraciones según armadura y alteraciones previas del compás;
//! - altura escrita y armadura transportadas para instrumentos transpositores;
//! - notas fuera del registro del instrumento resaltadas.
//!
//! Cada nota lleva `xml:id = "n<uuid sin guiones>_<desplazamiento>"` para que
//! la interfaz identifique la nota del modelo al hacer clic.

use std::collections::HashMap;
use std::fmt::Write as _;

use accordo_domain::instruments;
use accordo_domain::{
    ClefSign, KeySignature, NoteEvent, Project, SpelledPitch, Step, TimeSignature, Track,
};

/// Color de las notas fuera del registro del instrumento.
pub const OUT_OF_RANGE_COLOR: &str = "#D08A1E";
/// Compases mínimos que se muestran (para tener dónde escribir).
pub const MIN_MEASURES: usize = 4;

/// Resultado del grabado de una pista.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreRender {
    pub mei: String,
    /// Tic de inicio de cada compás, más el final del último.
    pub measure_bounds: Vec<u64>,
}

struct Group<'a> {
    start: u64,
    dur: u64,
    notes: Vec<&'a NoteEvent>,
}

/// Figuras: (tics, @dur, puntillos, tics de la figura sin puntillo).
const NOTE_VALUES: [(u64, &str, u8, u64); 13] = [
    (5760, "1", 1, 3840),
    (3840, "1", 0, 3840),
    (2880, "2", 1, 1920),
    (1920, "2", 0, 1920),
    (1440, "4", 1, 960),
    (960, "4", 0, 960),
    (720, "8", 1, 480),
    (480, "8", 0, 480),
    (360, "16", 1, 240),
    (240, "16", 0, 240),
    (120, "32", 0, 120),
    (60, "64", 0, 60),
    (30, "128", 0, 30),
];

/// Ventana de valoración especial: `num` figuras en el tiempo de `numbase`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub start: u64,
    pub end: u64,
    pub num: u8,
    pub numbase: u8,
}

/// Valoración especial a la que pertenece una figura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TupletRef {
    /// Índice de la ventana dentro del compás y la capa.
    pub id: usize,
    pub num: u8,
    pub numbase: u8,
}

/// Ventanas de valoración especial de una capa en un compás (posiciones
/// relativas al compás).
/// - Compases simples: tresillos de negras (dos pulsos), de corcheas (un
///   pulso) o de semicorcheas (medio pulso).
/// - Compases compuestos: dosillos (2:3) y cuatrillos (4:3) en un pulso.
///
/// Otras agrupaciones (quintillos…) se aproximan con figuras binarias.
fn tuplet_windows(points: &[u64], bar: u64, beat: u64, compound: bool) -> Vec<Window> {
    if beat % 48 != 0 {
        return Vec::new();
    }
    let inner = |w: u64, span: u64| -> Vec<u64> {
        let mut v: Vec<u64> = points
            .iter()
            .copied()
            .filter(|&p| p > w && p < w + span)
            .map(|p| p - w)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    if compound {
        // Dosillo: el pulso partido exactamente en dos (se prefiere a dos
        // corcheas con puntillo, como se escribe habitualmente en 6/8).
        // Cuatrillo: cuartos de pulso que no caen en semicorcheas.
        let mut out = Vec::new();
        let mut w = 0;
        while w + beat <= bar {
            let pts = inner(w, beat);
            let (num, numbase) = if pts == [beat / 2] {
                (2, 3)
            } else if !pts.is_empty()
                && pts.iter().all(|&p| p % (beat / 4) == 0)
                && pts.iter().any(|&p| p % (beat / 6) != 0)
            {
                (4, 3)
            } else {
                (0, 0)
            };
            if num > 0 {
                out.push(Window {
                    start: w,
                    end: w + beat,
                    num,
                    numbase,
                });
            }
            w += beat;
        }
        return out;
    }
    let triplet = |start: u64, end: u64| Window {
        start,
        end,
        num: 3,
        numbase: 2,
    };
    let inner = |w: u64, span: u64| -> Vec<u64> {
        points
            .iter()
            .copied()
            .filter(|&p| p > w && p < w + span)
            .map(|p| p - w)
            .collect()
    };
    let binary = |x: u64, span: u64| x % (span / 16) == 0;
    let mut out: Vec<Window> = Vec::new();
    let mut w = 0;
    while w + beat <= bar {
        // Negras de tresillo: dos pulsos con todos los puntos en tercios.
        let two = 2 * beat;
        if w + two <= bar {
            let pts = inner(w, two);
            if !pts.is_empty()
                && pts.iter().all(|&p| p % (two / 3) == 0)
                && pts.iter().any(|&p| !binary(p, two))
                && pts.iter().all(|&p| p != beat)
            {
                out.push(triplet(w, w + two));
                w += two;
                continue;
            }
        }
        // Corcheas de tresillo: el pulso dividido en tercios.
        let pts = inner(w, beat);
        if !pts.is_empty()
            && pts.iter().all(|&p| p % (beat / 3) == 0)
            && pts.iter().any(|&p| !binary(p, beat))
        {
            out.push(triplet(w, w + beat));
        } else {
            // Semicorcheas de tresillo: cada mitad del pulso por separado.
            let half = beat / 2;
            for h in [w, w + half] {
                let pts = inner(h, half);
                if !pts.is_empty()
                    && pts.iter().all(|&p| p % (half / 3) == 0)
                    && pts.iter().any(|&p| !binary(p, half))
                {
                    out.push(triplet(h, h + half));
                }
            }
        }
        w += beat;
    }
    out
}

/// Como [`decompose`], pero dentro de las ventanas de valoración especial
/// escribe las figuras con su valor nominal (× num/numbase) y las marca.
fn decompose_tuplets(
    pos: u64,
    len: u64,
    beat: u64,
    is_rest: bool,
    compound: bool,
    windows: &[Window],
) -> Vec<(&'static str, u8, u64, Option<TupletRef>)> {
    let mut out = Vec::new();
    let (mut p, end) = (pos, pos + len);
    while p < end {
        if let Some((i, w)) = windows
            .iter()
            .enumerate()
            .find(|(_, w)| p >= w.start && p < w.end)
        {
            let q = end.min(w.end);
            let (num, base) = (w.num as u64, w.numbase as u64);
            let unit = (w.end - w.start) * num / base / num;
            let r = TupletRef {
                id: i,
                num: w.num,
                numbase: w.numbase,
            };
            for (d, dots, t) in decompose(
                (p - w.start) * num / base,
                (q - p) * num / base,
                unit,
                is_rest,
                false,
            ) {
                out.push((d, dots, t * base / num, Some(r)));
            }
            p = q;
        } else {
            let next = windows
                .iter()
                .map(|w| w.start)
                .filter(|&s| s > p)
                .min()
                .unwrap_or(u64::MAX);
            let q = end.min(next);
            for (d, dots, t) in decompose(p, q - p, beat, is_rest, compound) {
                out.push((d, dots, t, None));
            }
            p = q;
        }
    }
    out
}

/// Descompone `len` tics que empiezan en `pos` (relativo al compás) en figuras.
///
/// - Notas: cada figura empieza alineada a su valor sin puntillo.
/// - Silencios (convención de grabado): no cruzan un pulso salvo que empiecen
///   en él, ocupen pulsos completos y estén alineados a su propia duración;
///   puntillos solo en compases compuestos.
fn decompose(
    mut pos: u64,
    mut len: u64,
    beat: u64,
    is_rest: bool,
    compound: bool,
) -> Vec<(&'static str, u8, u64)> {
    let mut out = Vec::new();
    while len >= 30 {
        let fits = |v: &&(u64, &str, u8, u64)| {
            if v.0 > len {
                return false;
            }
            if !is_rest {
                // En compases compuestos, una figura de pulsos completos
                // (negra con puntillo, blanca con puntillo) puede empezar en
                // cualquier pulso.
                let whole_beats = compound && pos % beat == 0 && v.0 % beat == 0;
                return pos % v.3 == 0 || whole_beats;
            }
            if v.2 > 0 && !compound {
                return false;
            }
            let whole_beats = pos % beat == 0 && v.0 % beat == 0 && pos % v.0 == 0;
            let within_beat = pos / beat == (pos + v.0 - 1) / beat;
            whole_beats || within_beat
        };
        let pick = NOTE_VALUES
            .iter()
            .find(fits)
            .or_else(|| NOTE_VALUES.iter().find(|v| v.0 <= len))
            .expect("30 tics siempre caben");
        out.push((pick.1, pick.2, pick.0));
        pos += pick.0;
        len -= pick.0;
    }
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn keysig_attr(key: KeySignature) -> String {
    match key.fifths {
        0 => "0".into(),
        f if f > 0 => format!("{f}s"),
        f => format!("{}f", -f),
    }
}

fn accid_written(alter: i8) -> &'static str {
    match alter {
        -2 => "ff",
        -1 => "f",
        1 => "s",
        2 => "x",
        _ => "n",
    }
}

fn accid_gestural(alter: i8) -> &'static str {
    match alter {
        -2 => "ff",
        -1 => "f",
        1 => "s",
        2 => "ss",
        _ => "n",
    }
}

fn pname(step: Step) -> &'static str {
    ["c", "d", "e", "f", "g", "a", "b"][step as usize]
}

/// Asigna notas a capas: mismas inicio y duración forman acorde; si una nota
/// se superpone con la anterior de su capa, pasa a la siguiente capa.
fn assign_layers<'a>(mut notes: Vec<&'a NoteEvent>) -> Vec<Vec<Group<'a>>> {
    notes.sort_by(|a, b| {
        (a.start, std::cmp::Reverse(a.duration), a.pitch.midi()).cmp(&(
            b.start,
            std::cmp::Reverse(b.duration),
            b.pitch.midi(),
        ))
    });
    let mut layers: Vec<Vec<Group>> = Vec::new();
    for n in notes {
        let mut li = (n.voice.max(1) - 1) as usize;
        loop {
            if layers.len() <= li {
                layers.resize_with(li + 1, Vec::new);
            }
            let layer = &mut layers[li];
            match layer.last_mut() {
                Some(last) if last.start == n.start.0 && last.dur == n.duration.0 => {
                    last.notes.push(n);
                    break;
                }
                Some(last) if n.start.0 < last.start + last.dur => li += 1,
                _ => {
                    layer.push(Group {
                        start: n.start.0,
                        dur: n.duration.0,
                        notes: vec![n],
                    });
                    break;
                }
            }
        }
    }
    if layers.is_empty() {
        layers.push(Vec::new());
    }
    layers
}

// ---------------------------------------------------------------------------
// Disposición intermedia: la comparten la salida MEI y la MusicXML.
// ---------------------------------------------------------------------------

/// Papel de una nota en una cadena de ligaduras de prolongación.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TieRole {
    Start,
    Middle,
    End,
}

/// Cómo se muestra la alteración de una nota.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accidental {
    /// Se dibuja (valor en semitonos; 0 = becuadro).
    Shown(i8),
    /// No se dibuja (la da la armadura o una alteración previa); valor que suena.
    Implied(i8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeamRole {
    Begin,
    Continue,
    End,
}

/// Nota escrita dentro de un evento (una sola o parte de un acorde).
#[derive(Clone, Debug, PartialEq)]
pub struct LaidNote {
    pub id: uuid::Uuid,
    /// Desplazamiento en tics desde el inicio de la nota del modelo.
    pub offset: u64,
    pub written: SpelledPitch,
    pub accidental: Accidental,
    pub tie: Option<TieRole>,
    pub out_of_range: bool,
    /// En pentagramas de percusión: sonido General MIDI y cabeza en «x».
    pub drum: Option<(u8, bool)>,
}

/// Posición escrita de un sonido de percusión General MIDI en el pentagrama
/// de batería (convención habitual: bombo en el primer espacio, caja en el
/// tercero, platillos con cabeza en «x» por encima del pentagrama).
pub fn drum_display(key: u8) -> (SpelledPitch, bool) {
    use accordo_domain::Step::*;
    let (step, octave, x) = match key {
        35 | 36 => (F, 4, false),
        37..=40 => (C, 5, key == 37 || key == 39),
        41 | 43 => (A, 4, false),
        45 | 47 => (D, 5, false),
        48 | 50 => (E, 5, false),
        42 | 46 => (G, 5, true),
        44 => (D, 4, true),
        49 | 52 | 55 | 57 => (A, 5, true),
        51 | 53 | 59 => (F, 5, true),
        54 | 56 | 69 | 70 | 73 | 74 | 75 | 76 | 77 => (B, 4, true),
        _ => (B, 4, false),
    };
    (
        SpelledPitch::new(step, 0, octave).expect("posición válida"),
        x,
    )
}

/// Sílaba de una estrofa.
#[derive(Clone, Debug, PartialEq)]
pub struct Syllable {
    /// Texto sin el guion final.
    pub text: String,
    /// Posición en la palabra, como en MusicXML: "single", "begin",
    /// "middle" o "end".
    pub syllabic: &'static str,
}

/// Figura o silencio de una capa.
#[derive(Clone, Debug, PartialEq)]
pub struct LaidEvent {
    /// Posición en tics desde el inicio del compás.
    pub pos: u64,
    pub ticks: u64,
    /// Valor MEI de la figura ("1", "2", "4", "8"…).
    pub dur: &'static str,
    pub dots: u8,
    pub beam: Option<BeamRole>,
    /// Vacío = silencio.
    pub notes: Vec<LaidNote>,
    /// Articulaciones (solo en el primer fragmento de la nota).
    pub articulations: Vec<accordo_domain::Articulation>,
    /// Dinámica que empieza aquí.
    pub dynamic: Option<accordo_domain::Dynamic>,
    /// Sílabas por estrofa (índice 0 = estrofa 1).
    pub lyrics: Vec<Option<Syllable>>,
    /// Ligaduras de expresión que empiezan aquí: id de la nota final.
    pub slurs: Vec<uuid::Uuid>,
    /// Tresillo (3:2) al que pertenece la figura, numerado dentro del compás.
    /// `dur` y `dots` son la figura escrita; `ticks`, la duración real.
    pub tuplet: Option<TupletRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidLayer {
    /// Número de capa/voz (desde 1).
    pub n: usize,
    /// `true` si la capa está vacía en todo el compás (silencio de compás).
    pub whole_rest: bool,
    pub events: Vec<LaidEvent>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidMeasure {
    pub start: u64,
    pub end: u64,
    pub signature: TimeSignature,
    pub signature_changed: bool,
    /// Armadura escrita (ya transportada) vigente en el compás.
    pub written_key: KeySignature,
    pub key_changed: bool,
    /// Capas por pentagrama.
    pub staves: Vec<Vec<LaidLayer>>,
}

/// Partitura de una parte lista para serializar.
pub struct Layout<'a> {
    pub part: &'a accordo_domain::Part,
    pub def: Option<&'static instruments::InstrumentDef>,
    pub measures: Vec<LaidMeasure>,
    pub bounds: Vec<u64>,
}

impl Layout<'_> {
    pub fn is_percussion_staff(&self, s: usize) -> bool {
        self.part
            .staves
            .get(s)
            .is_some_and(|st| st.clef.sign == ClefSign::Percussion)
    }
}

/// Calcula la disposición de la parte de una pista. `None` si no tiene parte.
pub fn layout_track<'a>(project: &Project, track: &'a Track) -> Option<Layout<'a>> {
    let part = track.part.as_ref()?;
    let def = instruments::instrument(&part.instrument_id);
    let staff_count = part.staves.len().max(1);

    // Compases con notas + uno vacío para seguir escribiendo (mínimo MIN_MEASURES).
    let end = part
        .notes
        .iter()
        .map(|n| n.start.0 + n.duration.0)
        .max()
        .unwrap_or(0);
    let mut with_notes = 0u32;
    while project.meter.bar_start(with_notes).0 < end {
        with_notes += 1;
    }
    let total = MIN_MEASURES.max(with_notes as usize + 1);
    let bounds: Vec<u64> = (0..=total as u32)
        .map(|b| project.meter.bar_start(b).0)
        .collect();

    let staves: Vec<Vec<Vec<Group>>> = (0..staff_count)
        .map(|s| {
            assign_layers(
                part.notes
                    .iter()
                    .filter(|n| (n.staff as usize).min(staff_count - 1) == s)
                    .collect(),
            )
        })
        .collect();

    let concert_key = |tick: u64| project.keys.key_at(accordo_domain::Tick(tick));
    // Intervalo de concierto → escrito, ajustado para no producir armaduras teóricas.
    let written_iv = |key: KeySignature| part.transposition.inverse().respell_for_key(key);
    let written_key =
        |key: KeySignature| -> KeySignature { key.transpose(written_iv(key)).unwrap_or(key) };

    let mut measures = Vec::with_capacity(bounds.len() - 1);
    let mut prev: Option<(TimeSignature, KeySignature)> = None;
    for m in 0..bounds.len() - 1 {
        let (ms, me) = (bounds[m], bounds[m + 1]);
        let sig = project.meter.signature_at_bar(m as u32);
        let key = concert_key(ms);
        let compound = sig.numerator % 3 == 0 && sig.numerator > 3 && sig.denominator >= 8;
        // Pulso: la unidad del denominador, o tres de ellas en compases compuestos.
        let beat = sig.beat_ticks() * if compound { 3 } else { 1 };
        let wkey = written_key(key);
        let iv = written_iv(key);

        let mut laid_staves = Vec::with_capacity(staff_count);
        for (si, layers) in staves.iter().enumerate() {
            let percussion = part
                .staves
                .get(si)
                .is_some_and(|st| st.clef.sign == ClefSign::Percussion);
            let mut laid_layers = Vec::new();
            for (li, layer) in layers.iter().enumerate() {
                let in_measure: Vec<&Group> = layer
                    .iter()
                    .filter(|g| g.start < me && g.start + g.dur > ms)
                    .collect();
                if in_measure.is_empty() && li > 0 {
                    continue;
                }
                if in_measure.is_empty() {
                    laid_layers.push(LaidLayer {
                        n: li + 1,
                        whole_rest: true,
                        events: Vec::new(),
                    });
                    continue;
                }
                let mut accidentals: HashMap<(Step, i8), i8> = HashMap::new();
                let mut cursor = ms;
                let mut events: Vec<LaidEvent> = Vec::new();
                let points: Vec<u64> = in_measure
                    .iter()
                    .flat_map(|g| [g.start.max(ms) - ms, (g.start + g.dur).min(me) - ms])
                    .collect();
                let windows = tuplet_windows(&points, me - ms, beat, compound);
                for g in in_measure {
                    let s = g.start.max(ms);
                    let e = (g.start + g.dur).min(me);
                    if s > cursor {
                        push_rests(
                            &mut events,
                            cursor - ms,
                            s - cursor,
                            beat,
                            compound,
                            &windows,
                        );
                    }
                    let pieces = decompose_tuplets(s - ms, e - s, beat, false, compound, &windows);
                    let mut offset = s - g.start;
                    for (i, (dur, dots, ticks, tuplet)) in pieces.iter().enumerate() {
                        let starts_before = i > 0 || g.start < ms;
                        let continues = i + 1 < pieces.len() || g.start + g.dur > me;
                        let tie = match (starts_before, continues) {
                            (false, true) => Some(TieRole::Start),
                            (true, true) => Some(TieRole::Middle),
                            (true, false) => Some(TieRole::End),
                            (false, false) => None,
                        };
                        let mut notes = Vec::with_capacity(g.notes.len());
                        for note in &g.notes {
                            if percussion {
                                let key = note.pitch.midi();
                                let (written, x) = drum_display(key);
                                notes.push(LaidNote {
                                    id: note.id,
                                    offset,
                                    written,
                                    accidental: Accidental::Implied(0),
                                    tie,
                                    out_of_range: false,
                                    drum: Some((key, x)),
                                });
                                continue;
                            }
                            let written = note.pitch.transpose(iv).unwrap_or_else(|_| {
                                let midi = (note.pitch.midi() as i32
                                    - part.transposition.semitones as i32)
                                    .clamp(0, 127);
                                SpelledPitch::spell_midi(midi as u8, wkey)
                            });
                            let slot = (written.step, written.octave);
                            let current = accidentals
                                .get(&slot)
                                .copied()
                                .unwrap_or_else(|| wkey.alter_for(written.step));
                            let accidental = if matches!(tie, Some(TieRole::Middle | TieRole::End))
                                || current == written.alter
                            {
                                Accidental::Implied(written.alter)
                            } else {
                                Accidental::Shown(written.alter)
                            };
                            accidentals.insert(slot, written.alter);
                            notes.push(LaidNote {
                                id: note.id,
                                offset,
                                written,
                                accidental,
                                tie,
                                out_of_range: def.is_some_and(|d| !d.in_range(note.pitch.midi())),
                                drum: None,
                            });
                        }
                        // Marcas de la nota solo en su primer fragmento.
                        let first_piece = offset == 0;
                        let mut articulations = Vec::new();
                        let mut dynamic = None;
                        let mut lyrics: Vec<Option<Syllable>> = Vec::new();
                        let mut slurs = Vec::new();
                        if first_piece {
                            slurs = g
                                .notes
                                .iter()
                                .filter_map(|n| n.slur_to)
                                .filter(|to| part.notes.iter().any(|n| n.id == *to))
                                .collect();
                            for n in &g.notes {
                                for a in &n.articulations {
                                    if !articulations.contains(a) {
                                        articulations.push(*a);
                                    }
                                }
                            }
                            dynamic = g.notes.iter().find_map(|n| n.dynamic);
                            let verses = g.notes.iter().map(|n| n.verse_count()).max().unwrap_or(0);
                            lyrics = (1..=verses)
                                .map(|v| {
                                    g.notes.iter().find_map(|n| n.verse(v)).map(|t| Syllable {
                                        text: t.to_owned(),
                                        syllabic: "",
                                    })
                                })
                                .collect();
                        }
                        events.push(LaidEvent {
                            pos: offset + g.start - ms,
                            ticks: *ticks,
                            dur,
                            dots: *dots,
                            beam: None,
                            notes,
                            articulations,
                            dynamic,
                            lyrics,
                            slurs,
                            tuplet: *tuplet,
                        });
                        offset += ticks;
                    }
                    cursor = e;
                }
                if cursor < me {
                    push_rests(
                        &mut events,
                        cursor - ms,
                        me - cursor,
                        beat,
                        compound,
                        &windows,
                    );
                }
                assign_beams(&mut events, beat);
                laid_layers.push(LaidLayer {
                    n: li + 1,
                    whole_rest: false,
                    events,
                });
            }
            laid_staves.push(laid_layers);
        }
        let (signature_changed, key_changed) = match prev {
            None => (true, true),
            Some((ps, pk)) => (ps != sig, pk != key),
        };
        prev = Some((sig, key));
        measures.push(LaidMeasure {
            start: ms,
            end: me,
            signature: sig,
            signature_changed,
            written_key: wkey,
            key_changed,
            staves: laid_staves,
        });
    }
    assign_syllables(&mut measures, staff_count);
    Some(Layout {
        part,
        def,
        measures,
        bounds,
    })
}

fn push_rests(
    events: &mut Vec<LaidEvent>,
    pos: u64,
    len: u64,
    beat: u64,
    compound: bool,
    windows: &[Window],
) {
    let mut p = pos;
    for (dur, dots, ticks, tuplet) in decompose_tuplets(pos, len, beat, true, compound, windows) {
        events.push(LaidEvent {
            pos: p,
            ticks,
            dur,
            dots,
            beam: None,
            notes: Vec::new(),
            articulations: Vec::new(),
            dynamic: None,
            lyrics: Vec::new(),
            slurs: Vec::new(),
            tuplet,
        });
        p += ticks;
    }
}

/// Une las sílabas por voz: una sílaba que termina en «-» continúa en la
/// siguiente sílaba de la misma voz (aunque esté en otro compás).
fn assign_syllables(measures: &mut [LaidMeasure], staff_count: usize) {
    for s in 0..staff_count {
        let layers = measures
            .iter()
            .map(|m| m.staves.get(s).map_or(0, Vec::len))
            .max()
            .unwrap_or(0);
        for li in 0..layers {
            // Continuación de palabra por estrofa.
            let mut continues: Vec<bool> = Vec::new();
            for m in measures.iter_mut() {
                let Some(layer) = m.staves.get_mut(s).and_then(|l| l.get_mut(li)) else {
                    continue;
                };
                for e in &mut layer.events {
                    if continues.len() < e.lyrics.len() {
                        continues.resize(e.lyrics.len(), false);
                    }
                    for (v, slot) in e.lyrics.iter_mut().enumerate() {
                        let Some(syl) = slot else {
                            continue;
                        };
                        let word = syl.text.trim_end_matches('-');
                        let hyphen = word.len() < syl.text.len() && !word.is_empty();
                        syl.syllabic = match (continues[v], hyphen) {
                            (false, false) => "single",
                            (false, true) => "begin",
                            (true, true) => "middle",
                            (true, false) => "end",
                        };
                        if hyphen {
                            syl.text = word.to_owned();
                        }
                        continues[v] = hyphen;
                    }
                }
            }
        }
    }
}

/// Agrupa con barra las corcheas (o menores) contiguas dentro del mismo pulso.
fn assign_beams(events: &mut [LaidEvent], beat: u64) {
    let beamable =
        |e: &LaidEvent| !e.notes.is_empty() && e.ticks < 960 && !matches!(e.dur, "1" | "2" | "4");
    let fits = |e: &LaidEvent| beamable(e) && (e.pos + e.ticks - 1) / beat == e.pos / beat;
    let mut i = 0;
    while i < events.len() {
        let mut j = i;
        if fits(&events[i]) {
            while j + 1 < events.len()
                && fits(&events[j + 1])
                && events[j + 1].pos / beat == events[i].pos / beat
                && events[j + 1].pos == events[j].pos + events[j].ticks
                && events[j + 1].tuplet == events[i].tuplet
            {
                j += 1;
            }
        }
        if j > i {
            events[i].beam = Some(BeamRole::Begin);
            for e in &mut events[i + 1..j] {
                e.beam = Some(BeamRole::Continue);
            }
            events[j].beam = Some(BeamRole::End);
        }
        i = j + 1;
    }
}

// ---------------------------------------------------------------------------
// Salida MEI
// ---------------------------------------------------------------------------

/// Graba la parte de una pista en MEI. `None` si la pista no tiene parte musical.
pub fn render_track(project: &Project, track: &Track) -> Option<ScoreRender> {
    let layout = layout_track(project, track)?;
    let part = layout.part;
    let staff_count = part.staves.len().max(1);
    let mut mei = String::with_capacity(4096 + part.notes.len() * 160);
    let title = xml_escape(&project.title);
    let label = xml_escape(layout.def.map_or(track.name.as_str(), |d| d.name_es));
    let _ = write!(
        mei,
        r#"<?xml version="1.0" encoding="UTF-8"?><mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><meiHead><fileDesc><titleStmt><title>{title}</title></titleStmt><pubStmt/></fileDesc></meiHead><music><body><mdiv><score>"#
    );
    let first = &layout.measures[0];
    let _ = write!(
        mei,
        r#"<scoreDef meter.count="{}" meter.unit="{}"><staffGrp{}>"#,
        first.signature.numerator,
        first.signature.denominator,
        if staff_count > 1 {
            format!(r#" symbol="brace" bar.thru="true" label="{label}""#)
        } else {
            String::new()
        }
    );
    for (s, staff) in part.staves.iter().enumerate() {
        let c = staff.clef;
        let (shape, line) = match c.sign {
            ClefSign::G | ClefSign::Tab => ("G", 2),
            ClefSign::F => ("F", c.line),
            ClefSign::C => ("C", c.line),
            ClefSign::Percussion => ("perc", c.line),
        };
        let dis = match c.octave_shift {
            -1 => r#" clef.dis="8" clef.dis.place="below""#,
            1 => r#" clef.dis="8" clef.dis.place="above""#,
            _ => "",
        };
        let keysig = if layout.is_percussion_staff(s) {
            "0".into()
        } else {
            keysig_attr(first.written_key)
        };
        let lbl = if staff_count == 1 {
            format!(r#" label="{label}""#)
        } else {
            String::new()
        };
        let _ = write!(
            mei,
            r#"<staffDef n="{}" lines="{}" clef.shape="{shape}"{}{dis} keysig="{keysig}"{lbl}/>"#,
            s + 1,
            staff.lines.max(1),
            // Verovio coloca las notas de percusión como en clave de sol solo
            // si la clave de percusión no lleva línea.
            if shape == "perc" {
                String::new()
            } else {
                format!(r#" clef.line="{line}""#)
            },
        );
    }
    mei.push_str("</staffGrp></scoreDef><section>");

    for (m, measure) in layout.measures.iter().enumerate() {
        if m > 0 && (measure.signature_changed || measure.key_changed) {
            mei.push_str("<scoreDef");
            if measure.signature_changed {
                let _ = write!(
                    mei,
                    r#" meter.count="{}" meter.unit="{}""#,
                    measure.signature.numerator, measure.signature.denominator
                );
            }
            mei.push('>');
            if measure.key_changed {
                mei.push_str("<staffGrp>");
                for s in 0..staff_count {
                    if !layout.is_percussion_staff(s) {
                        let _ = write!(
                            mei,
                            r#"<staffDef n="{}" keysig="{}"/>"#,
                            s + 1,
                            keysig_attr(measure.written_key)
                        );
                    }
                }
                mei.push_str("</staffGrp>");
            }
            mei.push_str("</scoreDef>");
        }
        let _ = write!(mei, r#"<measure n="{}" xml:id="m{}">"#, m + 1, m + 1);
        let mut controls = String::new();
        for (s, layers) in measure.staves.iter().enumerate() {
            let _ = write!(mei, r#"<staff n="{}">"#, s + 1);
            for layer in layers {
                let _ = write!(mei, r#"<layer n="{}">"#, layer.n);
                if layer.whole_rest {
                    mei.push_str("<mRest/>");
                }
                for (ei, e) in layer.events.iter().enumerate() {
                    let prev_tuplet = ei.checked_sub(1).and_then(|i| layer.events[i].tuplet);
                    if let Some(t) = e.tuplet.filter(|t| Some(*t) != prev_tuplet) {
                        let _ = write!(mei, r#"<tuplet num="{}" numbase="{}">"#, t.num, t.numbase);
                    }
                    if e.beam == Some(BeamRole::Begin) {
                        mei.push_str("<beam>");
                    }
                    write_mei_event(&mut mei, e);
                    if let Some(first) = e.notes.first() {
                        let start = format!("#n{}_{}", first.id.simple(), first.offset);
                        if let Some(d) = e.dynamic {
                            let _ = write!(
                                controls,
                                r#"<dynam staff="{}" startid="{start}">{}</dynam>"#,
                                s + 1,
                                d.symbol()
                            );
                        }
                        for end in &e.slurs {
                            let _ = write!(
                                controls,
                                r##"<slur staff="{}" startid="{start}" endid="#n{}_0"/>"##,
                                s + 1,
                                end.simple()
                            );
                        }
                        if e.articulations
                            .contains(&accordo_domain::Articulation::Fermata)
                        {
                            let _ = write!(
                                controls,
                                r#"<fermata staff="{}" startid="{start}"/>"#,
                                s + 1
                            );
                        }
                    }
                    if e.beam == Some(BeamRole::End) {
                        mei.push_str("</beam>");
                    }
                    let next_tuplet = layer.events.get(ei + 1).and_then(|n| n.tuplet);
                    if e.tuplet.is_some() && e.tuplet != next_tuplet {
                        mei.push_str("</tuplet>");
                    }
                }
                mei.push_str("</layer>");
            }
            mei.push_str("</staff>");
        }
        mei.push_str(&controls);
        mei.push_str("</measure>");
    }
    mei.push_str("</section></score></mdiv></body></music></mei>");
    Some(ScoreRender {
        mei,
        measure_bounds: layout.bounds,
    })
}

fn write_mei_event(mei: &mut String, e: &LaidEvent) {
    let dots_attr = if e.dots > 0 {
        format!(r#" dots="{}""#, e.dots)
    } else {
        String::new()
    };
    if e.notes.is_empty() {
        let _ = write!(mei, r#"<rest dur="{}"{dots_attr}/>"#, e.dur);
        return;
    }
    let chord = e.notes.len() > 1;
    let artic: Vec<&str> = e
        .articulations
        .iter()
        .filter_map(|a| match a {
            accordo_domain::Articulation::Staccato => Some("stacc"),
            accordo_domain::Articulation::Accent => Some("acc"),
            accordo_domain::Articulation::Tenuto => Some("ten"),
            accordo_domain::Articulation::Marcato => Some("marc"),
            accordo_domain::Articulation::Fermata => None,
        })
        .collect();
    let artic_xml = if artic.is_empty() {
        String::new()
    } else {
        format!(r#"<artic artic="{}"/>"#, artic.join(" "))
    };
    if chord {
        let _ = write!(mei, r#"<chord dur="{}"{dots_attr}>{artic_xml}"#, e.dur);
    }
    for (i, n) in e.notes.iter().enumerate() {
        let accid = match n.accidental {
            Accidental::Shown(a) => format!(r#" accid="{}""#, accid_written(a)),
            Accidental::Implied(0) => String::new(),
            Accidental::Implied(a) => format!(r#" accid.ges="{}""#, accid_gestural(a)),
        };
        let tie = match n.tie {
            Some(TieRole::Start) => r#" tie="i""#,
            Some(TieRole::Middle) => r#" tie="m""#,
            Some(TieRole::End) => r#" tie="t""#,
            None => "",
        };
        let mut children = String::new();
        if !chord {
            children.push_str(&artic_xml);
        }
        if i == 0 {
            for (v, syl) in e.lyrics.iter().enumerate() {
                let Some(syl) = syl else { continue };
                let attrs = match syl.syllabic {
                    "begin" => r#" wordpos="i" con="d""#,
                    "middle" => r#" wordpos="m" con="d""#,
                    "end" => r#" wordpos="t""#,
                    _ => "",
                };
                let _ = write!(
                    children,
                    r#"<verse n="{}"><syl{attrs}>{}</syl></verse>"#,
                    v + 1,
                    xml_escape(&syl.text)
                );
            }
        }
        let close = if children.is_empty() {
            "/>".to_owned()
        } else {
            format!(">{children}</note>")
        };
        let _ = write!(
            mei,
            r#"<note xml:id="n{}_{}" pname="{}" oct="{}"{}{}{}{}{}{close}"#,
            n.id.simple(),
            n.offset,
            pname(n.written.step),
            n.written.octave,
            if chord {
                String::new()
            } else {
                format!(r#" dur="{}"{dots_attr}"#, e.dur)
            },
            accid,
            tie,
            if n.out_of_range {
                format!(r#" color="{OUT_OF_RANGE_COLOR}""#)
            } else {
                String::new()
            },
            if n.drum.is_some_and(|d| d.1) {
                r#" head.shape="x""#
            } else {
                ""
            },
        );
    }
    if chord {
        mei.push_str("</chord>");
    }
}

pub mod musicxml;

/// Extrae el identificador de nota del modelo desde un `xml:id` de MEI.
pub fn note_id_from_xml_id(xml_id: &str) -> Option<uuid::Uuid> {
    let hex = xml_id.strip_prefix('n')?.split('_').next()?;
    uuid::Uuid::try_parse(hex).ok()
}

#[cfg(test)]
mod tests;
