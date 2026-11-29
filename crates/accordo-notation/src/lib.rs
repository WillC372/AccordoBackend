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
                return pos % v.3 == 0;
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

struct StaffCtx<'a> {
    n: usize,
    layers: Vec<Vec<Group<'a>>>,
}

/// Graba la parte de una pista. `None` si la pista no tiene parte musical.
pub fn render_track(project: &Project, track: &Track) -> Option<ScoreRender> {
    let part = track.part.as_ref()?;
    let def = instruments::instrument(&part.instrument_id);
    let staff_count = part.staves.len().max(1);

    // Compases a mostrar.
    let end = part
        .notes
        .iter()
        .map(|n| n.start.0 + n.duration.0)
        .max()
        .unwrap_or(0);
    // Compases con notas + uno vacío para seguir escribiendo (mínimo MIN_MEASURES).
    let mut with_notes = 0u32;
    while project.meter.bar_start(with_notes).0 < end {
        with_notes += 1;
    }
    let total = MIN_MEASURES.max(with_notes as usize + 1);
    let bounds: Vec<u64> = (0..=total as u32)
        .map(|b| project.meter.bar_start(b).0)
        .collect();

    let staves: Vec<StaffCtx> = (0..staff_count)
        .map(|s| StaffCtx {
            n: s + 1,
            layers: assign_layers(
                part.notes
                    .iter()
                    .filter(|n| (n.staff as usize).min(staff_count - 1) == s)
                    .collect(),
            ),
        })
        .collect();

    let concert_key = |tick: u64| project.keys.key_at(accordo_domain::Tick(tick));
    // Intervalo de concierto → escrito, ajustado para no producir armaduras teóricas.
    let written_iv = |key: KeySignature| part.transposition.inverse().respell_for_key(key);
    let written_key =
        |key: KeySignature| -> KeySignature { key.transpose(written_iv(key)).unwrap_or(key) };
    let is_percussion = |s: usize| {
        part.staves
            .get(s)
            .is_some_and(|st| st.clef.sign == ClefSign::Percussion)
    };

    let mut mei = String::with_capacity(4096 + part.notes.len() * 160);
    let title = xml_escape(&project.title);
    let label = xml_escape(def.map_or(track.name.as_str(), |d| d.name_es));
    let _ = write!(
        mei,
        r#"<?xml version="1.0" encoding="UTF-8"?><mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><meiHead><fileDesc><titleStmt><title>{title}</title></titleStmt><pubStmt/></fileDesc></meiHead><music><body><mdiv><score>"#
    );

    let first_sig = project.meter.signature_at_bar(0);
    let first_key = concert_key(0);
    let _ = write!(
        mei,
        r#"<scoreDef meter.count="{}" meter.unit="{}"><staffGrp{}>"#,
        first_sig.numerator,
        first_sig.denominator,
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
        let keysig = if is_percussion(s) {
            "0".into()
        } else {
            keysig_attr(written_key(first_key))
        };
        let lbl = if staff_count == 1 {
            format!(r#" label="{label}""#)
        } else {
            String::new()
        };
        let _ = write!(
            mei,
            r#"<staffDef n="{}" lines="{}" clef.shape="{shape}" clef.line="{line}"{dis} keysig="{keysig}"{lbl}/>"#,
            s + 1,
            staff.lines.max(1),
        );
    }
    mei.push_str("</staffGrp></scoreDef><section>");

    let mut prev_sig: TimeSignature = first_sig;
    let mut prev_key = first_key;
    for m in 0..bounds.len() - 1 {
        let (ms, me) = (bounds[m], bounds[m + 1]);
        let sig = project.meter.signature_at_bar(m as u32);
        let key = concert_key(ms);
        if m > 0 && (sig != prev_sig || key != prev_key) {
            mei.push_str("<scoreDef");
            if sig != prev_sig {
                let _ = write!(
                    mei,
                    r#" meter.count="{}" meter.unit="{}""#,
                    sig.numerator, sig.denominator
                );
            }
            mei.push('>');
            if key != prev_key {
                mei.push_str("<staffGrp>");
                for s in 0..staff_count {
                    if !is_percussion(s) {
                        let _ = write!(
                            mei,
                            r#"<staffDef n="{}" keysig="{}"/>"#,
                            s + 1,
                            keysig_attr(written_key(key))
                        );
                    }
                }
                mei.push_str("</staffGrp>");
            }
            mei.push_str("</scoreDef>");
        }
        prev_sig = sig;
        prev_key = key;
        let compound = sig.numerator % 3 == 0 && sig.numerator > 3 && sig.denominator >= 8;
        // Pulso: la unidad del denominador, o tres de ellas en compases compuestos.
        let beat = sig.beat_ticks() * if compound { 3 } else { 1 };
        let wkey = written_key(key);
        let iv = written_iv(key);

        let _ = write!(mei, r#"<measure n="{}" xml:id="m{}">"#, m + 1, m + 1);
        for staff in &staves {
            let _ = write!(mei, r#"<staff n="{}">"#, staff.n);
            for (li, layer) in staff.layers.iter().enumerate() {
                let in_measure: Vec<&Group> = layer
                    .iter()
                    .filter(|g| g.start < me && g.start + g.dur > ms)
                    .collect();
                if in_measure.is_empty() && li > 0 {
                    continue;
                }
                let _ = write!(mei, r#"<layer n="{}">"#, li + 1);
                if in_measure.is_empty() {
                    mei.push_str("<mRest/>");
                    mei.push_str("</layer>");
                    continue;
                }
                let mut accidentals: HashMap<(Step, i8), i8> = HashMap::new();
                let mut cursor = ms;
                let mut events: Vec<Event> = Vec::new();
                for g in in_measure {
                    let s = g.start.max(ms);
                    let e = (g.start + g.dur).min(me);
                    if s > cursor {
                        push_rests(&mut events, cursor - ms, s - cursor, beat, compound);
                    }
                    let pieces = decompose(s - ms, e - s, beat, false, compound);
                    let mut offset = s - g.start;
                    for (i, (dur, dots, ticks)) in pieces.iter().enumerate() {
                        let starts_before = i > 0 || g.start < ms;
                        let continues = i + 1 < pieces.len() || g.start + g.dur > me;
                        let tie = match (starts_before, continues) {
                            (false, true) => Some("i"),
                            (true, true) => Some("m"),
                            (true, false) => Some("t"),
                            (false, false) => None,
                        };
                        let chord = g.notes.len() > 1;
                        let dots_attr = if *dots > 0 {
                            format!(r#" dots="{dots}""#)
                        } else {
                            String::new()
                        };
                        let mut xml = String::new();
                        if chord {
                            let _ = write!(xml, r#"<chord dur="{dur}"{dots_attr}>"#);
                        }
                        for note in &g.notes {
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
                            let mut accid = String::new();
                            if matches!(tie, Some("m") | Some("t")) || current == written.alter {
                                if written.alter != 0 {
                                    let _ = write!(
                                        accid,
                                        r#" accid.ges="{}""#,
                                        accid_gestural(written.alter)
                                    );
                                }
                            } else {
                                let _ =
                                    write!(accid, r#" accid="{}""#, accid_written(written.alter));
                            }
                            accidentals.insert(slot, written.alter);
                            let out_of_range = def.is_some_and(|d| !d.in_range(note.pitch.midi()));
                            let _ = write!(
                                xml,
                                r#"<note xml:id="n{}_{}" pname="{}" oct="{}"{}{}{}{}/>"#,
                                note.id.simple(),
                                offset,
                                pname(written.step),
                                written.octave,
                                if chord {
                                    String::new()
                                } else {
                                    format!(r#" dur="{dur}"{dots_attr}"#)
                                },
                                accid,
                                tie.map(|t| format!(r#" tie="{t}""#)).unwrap_or_default(),
                                if out_of_range {
                                    format!(r#" color="{OUT_OF_RANGE_COLOR}""#)
                                } else {
                                    String::new()
                                },
                            );
                        }
                        if chord {
                            xml.push_str("</chord>");
                        }
                        events.push(Event {
                            pos: offset + g.start - ms,
                            ticks: *ticks,
                            beamable: *ticks < 960 && !matches!(*dur, "1" | "2" | "4"),
                            xml,
                        });
                        offset += ticks;
                    }
                    cursor = e;
                }
                if cursor < me {
                    push_rests(&mut events, cursor - ms, me - cursor, beat, compound);
                }
                write_beamed(&mut mei, &events, beat);
                mei.push_str("</layer>");
            }
            mei.push_str("</staff>");
        }
        mei.push_str("</measure>");
    }
    mei.push_str("</section></score></mdiv></body></music></mei>");
    Some(ScoreRender {
        mei,
        measure_bounds: bounds,
    })
}

/// Evento ya serializado de una capa, con su posición en el compás.
struct Event {
    pos: u64,
    ticks: u64,
    beamable: bool,
    xml: String,
}

fn push_rests(events: &mut Vec<Event>, pos: u64, len: u64, beat: u64, compound: bool) {
    let mut p = pos;
    for (dur, dots, ticks) in decompose(pos, len, beat, true, compound) {
        let dots_attr = if dots > 0 {
            format!(r#" dots="{dots}""#)
        } else {
            String::new()
        };
        events.push(Event {
            pos: p,
            ticks,
            beamable: false,
            xml: format!(r#"<rest dur="{dur}"{dots_attr}/>"#),
        });
        p += ticks;
    }
}

/// Escribe los eventos agrupando con barra las corcheas (o menores) contiguas
/// que caen dentro del mismo pulso.
fn write_beamed(mei: &mut String, events: &[Event], beat: u64) {
    let mut i = 0;
    while i < events.len() {
        let e = &events[i];
        let beat_of = |ev: &Event| ev.pos / beat;
        let fits = |ev: &Event| ev.beamable && (ev.pos + ev.ticks - 1) / beat == beat_of(ev);
        let mut j = i;
        if fits(e) {
            while j + 1 < events.len()
                && fits(&events[j + 1])
                && beat_of(&events[j + 1]) == beat_of(e)
                && events[j + 1].pos == events[j].pos + events[j].ticks
            {
                j += 1;
            }
        }
        if j > i {
            mei.push_str("<beam>");
            for ev in &events[i..=j] {
                mei.push_str(&ev.xml);
            }
            mei.push_str("</beam>");
        } else {
            mei.push_str(&e.xml);
        }
        i = j + 1;
    }
}

/// Extrae el identificador de nota del modelo desde un `xml:id` de MEI.
pub fn note_id_from_xml_id(xml_id: &str) -> Option<uuid::Uuid> {
    let hex = xml_id.strip_prefix('n')?.split('_').next()?;
    uuid::Uuid::try_parse(hex).ok()
}

#[cfg(test)]
mod tests;
