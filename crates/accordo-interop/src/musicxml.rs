//! Importación de MusicXML (partwise; `.musicxml`, `.xml` y `.mxl` comprimido).
//!
//! Se importan alturas, duraciones, acordes, voces, pentagramas, ligaduras de
//! prolongación, claves, armaduras, compases, transposición y tempo. Se
//! ignoran (por ahora) notas de adorno, notas guía, letras, dinámicas y
//! articulaciones.

use std::collections::HashMap;
use std::io::Read;

use accordo_domain::instruments::{self, InstrumentDef};
use accordo_domain::{
    Clef, ClefSign, Interval, KeyChange, KeySignature, MeterChange, Mode, NoteEvent, PPQ,
    SpelledPitch, Staff, Step, TempoChange, Tick, TimeSignature, Track,
};
use roxmltree::{Document, Node, ParsingOptions};

use crate::{ImportedScore, InteropError};

/// Tamaño máximo descomprimido aceptado (protección ante archivos maliciosos).
const MAX_BYTES: u64 = 32 * 1024 * 1024;

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn text<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(n, name).and_then(|c| c.text()).map(str::trim)
}

fn num<T: std::str::FromStr>(n: Node, name: &str) -> Option<T> {
    text(n, name)?.parse().ok()
}

/// Convierte una duración en divisiones de MusicXML a tics de ACCORDO.
fn to_ticks(d: i64, divisions: u64) -> u64 {
    (d.max(0) as u64) * PPQ as u64 / divisions.max(1)
}

/// Extrae el XML principal de un `.mxl` (ZIP) o devuelve el texto tal cual.
fn xml_text(bytes: &[u8]) -> Result<String, InteropError> {
    if !bytes.starts_with(b"PK") {
        return String::from_utf8(bytes.to_vec())
            .map_err(|_| InteropError::Midi("MusicXML is not UTF-8".into()));
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| InteropError::Midi(e.to_string()))?;
    let mut read = |name: &str| -> Result<String, InteropError> {
        let f = zip
            .by_name(name)
            .map_err(|e| InteropError::Midi(e.to_string()))?;
        let mut s = String::new();
        f.take(MAX_BYTES + 1).read_to_string(&mut s)?;
        if s.len() as u64 > MAX_BYTES {
            return Err(InteropError::Unsupported(
                "compressed MusicXML too large".into(),
            ));
        }
        Ok(s)
    };
    let container = read("META-INF/container.xml")?;
    let doc = Document::parse(&container).map_err(|e| InteropError::Midi(e.to_string()))?;
    let path = doc
        .descendants()
        .find(|n| n.has_tag_name("rootfile"))
        .and_then(|n| n.attribute("full-path"))
        .ok_or_else(|| InteropError::Midi("container.xml without rootfile".into()))?
        .to_owned();
    read(&path)
}

/// Instrumento del catálogo para el nombre de la parte o su programa MIDI.
fn instrument_for(name: &str, program: Option<u8>) -> &'static InstrumentDef {
    let lower = name.to_lowercase();
    if let Some(d) = instruments::CATALOG
        .iter()
        .find(|d| lower.contains(&d.name_es.to_lowercase()))
    {
        return d;
    }
    const ENGLISH: &[(&str, &str)] = &[
        ("piccolo", "woodwinds.piccolo"),
        ("flute", "woodwinds.flute"),
        ("oboe", "woodwinds.oboe"),
        ("english horn", "woodwinds.english_horn"),
        ("bass clarinet", "woodwinds.bass_clarinet"),
        ("clarinet", "woodwinds.clarinet_bb"),
        ("bassoon", "woodwinds.bassoon"),
        ("alto sax", "woodwinds.alto_sax"),
        ("tenor sax", "woodwinds.tenor_sax"),
        ("baritone sax", "woodwinds.baritone_sax"),
        ("soprano sax", "woodwinds.soprano_sax"),
        ("trumpet", "brass.trumpet_bb"),
        ("horn", "brass.horn_f"),
        ("trombone", "brass.trombone"),
        ("tuba", "brass.tuba"),
        ("violin", "strings.violin"),
        ("viola", "strings.viola"),
        ("cello", "strings.cello"),
        ("contrabass", "strings.contrabass"),
        ("double bass", "strings.contrabass"),
        ("electric bass", "strings.electric_bass"),
        ("bass guitar", "strings.electric_bass"),
        ("electric guitar", "strings.electric_guitar"),
        ("guitar", "strings.guitar"),
        ("harp", "strings.harp"),
        ("piano", "keys.piano"),
        ("organ", "keys.organ"),
        ("soprano", "voice.soprano"),
        ("mezzo", "voice.mezzo"),
        ("alto", "voice.alto"),
        ("tenor", "voice.tenor"),
        ("baritone", "voice.baritone"),
        ("bass", "voice.bass"),
        ("drum", "percussion.drums"),
        ("voice", "voice.soprano"),
    ];
    if let Some((_, id)) = ENGLISH.iter().find(|(k, _)| lower.contains(k)) {
        return instruments::instrument(id).expect("catalog id");
    }
    program
        .and_then(|p| instruments::CATALOG.iter().find(|d| d.gm_program == p))
        .unwrap_or_else(|| instruments::instrument("keys.piano").expect("catalog has piano"))
}

fn parse_clef(n: Node) -> Option<Clef> {
    let line: u8 = num(n, "line").unwrap_or(0);
    let shift = num::<i8>(n, "clef-octave-change").unwrap_or(0).clamp(-1, 1);
    let (sign, line) = match text(n, "sign")? {
        "G" => (ClefSign::G, if line == 0 { 2 } else { line }),
        "F" => (ClefSign::F, if line == 0 { 4 } else { line }),
        "C" => (ClefSign::C, if line == 0 { 3 } else { line }),
        "percussion" => (ClefSign::Percussion, 3),
        "TAB" => (ClefSign::Tab, 5),
        _ => return None,
    };
    Some(Clef {
        sign,
        line,
        octave_shift: shift,
    })
}

fn parse_step(s: &str) -> Option<Step> {
    Some(match s {
        "C" => Step::C,
        "D" => Step::D,
        "E" => Step::E,
        "F" => Step::F,
        "G" => Step::G,
        "A" => Step::A,
        "B" => Step::B,
        _ => return None,
    })
}

fn parse_mode(s: Option<&str>) -> Mode {
    match s.unwrap_or("major") {
        "minor" | "aeolian" => Mode::Minor,
        "dorian" => Mode::Dorian,
        "phrygian" => Mode::Phrygian,
        "lydian" => Mode::Lydian,
        "mixolydian" => Mode::Mixolydian,
        "locrian" => Mode::Locrian,
        _ => Mode::Major,
    }
}

/// Importa un MusicXML partwise como pistas nuevas con sus mapas de tiempo.
pub fn import_musicxml(bytes: &[u8]) -> Result<ImportedScore, InteropError> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(InteropError::Unsupported("MusicXML file too large".into()));
    }
    let xml = xml_text(bytes)?;
    let opts = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc =
        Document::parse_with_options(&xml, opts).map_err(|e| InteropError::Midi(e.to_string()))?;
    let root = doc.root_element();
    if root.has_tag_name("score-timewise") {
        return Err(InteropError::Unsupported("timewise MusicXML".into()));
    }
    if !root.has_tag_name("score-partwise") {
        return Err(InteropError::Midi("not a MusicXML score".into()));
    }

    // Lista de partes: nombre y programa MIDI.
    let mut names: HashMap<&str, (String, Option<u8>)> = HashMap::new();
    // Instrumento de percusión → sonido General MIDI (midi-unpitched − 1).
    let mut drum_keys: HashMap<&str, u8> = HashMap::new();
    if let Some(list) = child(root, "part-list") {
        for mi in list
            .descendants()
            .filter(|c| c.has_tag_name("midi-instrument"))
        {
            let key = mi
                .children()
                .find(|c| c.has_tag_name("midi-unpitched"))
                .and_then(|d| d.text())
                .and_then(|t| t.trim().parse::<u8>().ok());
            if let (Some(id), Some(k)) = (mi.attribute("id"), key) {
                drum_keys.insert(id, k.saturating_sub(1).min(127));
            }
        }
        for sp in list.children().filter(|c| c.has_tag_name("score-part")) {
            let id = sp.attribute("id").unwrap_or_default();
            let name = text(sp, "part-name").unwrap_or_default().to_owned();
            let program = sp
                .descendants()
                .find(|d| d.has_tag_name("midi-program"))
                .and_then(|d| d.text())
                .and_then(|t| t.trim().parse::<u8>().ok())
                .map(|p| p.saturating_sub(1));
            names.insert(id, (name, program));
        }
    }

    let mut tempo: Vec<TempoChange> = Vec::new();
    let mut meter: Vec<MeterChange> = Vec::new();
    let mut keys: Vec<KeyChange> = Vec::new();
    let mut tracks = Vec::new();

    for (pi, part_node) in root
        .children()
        .filter(|c| c.has_tag_name("part"))
        .enumerate()
    {
        let first = pi == 0;
        let (name, program) = names
            .get(part_node.attribute("id").unwrap_or_default())
            .cloned()
            .unwrap_or_default();
        let def = instrument_for(&name, program);
        let mut divisions: u64 = 1;
        let mut transposition = def.transposition;
        let mut clefs: HashMap<u8, Clef> = HashMap::new();
        let mut staves_count: u8 = 1;
        let mut sig = TimeSignature::new(4, 4).expect("4/4");
        let mut measure_start: u64 = 0;
        let mut notes: Vec<NoteEvent> = Vec::new();
        let mut open_ties: HashMap<(u8, u8, u8), usize> = HashMap::new();
        let mut open_slurs: HashMap<String, usize> = HashMap::new();
        let mut pending_dynamic: Option<accordo_domain::Dynamic> = None;

        for (mi, measure) in part_node
            .children()
            .filter(|c| c.has_tag_name("measure"))
            .enumerate()
        {
            let mut cursor: i64 = 0;
            let mut max_cursor: i64 = 0;
            let mut last_start: u64 = measure_start;
            for el in measure.children().filter(|c| c.is_element()) {
                match el.tag_name().name() {
                    "attributes" => {
                        if let Some(d) = num::<u64>(el, "divisions").filter(|d| *d > 0) {
                            divisions = d;
                        }
                        if let Some(s) = num::<u8>(el, "staves") {
                            staves_count = s.clamp(1, 4);
                        }
                        for c in el.children().filter(|c| c.has_tag_name("clef")) {
                            let n: u8 = c
                                .attribute("number")
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(1);
                            if let Some(clef) = parse_clef(c) {
                                clefs.insert(n, clef);
                            }
                        }
                        if let Some(t) = child(el, "transpose") {
                            let oct: i8 = num(t, "octave-change").unwrap_or(0);
                            let diatonic: i8 = num(t, "diatonic").unwrap_or(0);
                            let chromatic: i8 = num(t, "chromatic").unwrap_or(0);
                            transposition = Interval::new(diatonic + 7 * oct, chromatic + 12 * oct);
                        }
                        if let Some(k) = child(el, "key") {
                            if let Some(f) = num::<i8>(k, "fifths") {
                                let written_key =
                                    KeySignature::new(f.clamp(-7, 7), parse_mode(text(k, "mode")))
                                        .expect("clamped");
                                if first {
                                    let at = Tick(measure_start + to_ticks(cursor, divisions));
                                    let concert = written_key
                                        .transpose(transposition.respell_for_key(written_key))
                                        .unwrap_or(written_key);
                                    keys.retain(|c: &KeyChange| c.at != at);
                                    keys.push(KeyChange {
                                        at,
                                        key: concert,
                                        confidence: None,
                                    });
                                }
                            }
                        }
                        if let Some(t) = child(el, "time") {
                            if let (Some(b), Some(bt)) =
                                (num::<u8>(t, "beats"), num::<u8>(t, "beat-type"))
                            {
                                if let Ok(s) = TimeSignature::new(b, bt) {
                                    sig = s;
                                    if first {
                                        meter.retain(|m: &MeterChange| m.bar != mi as u32);
                                        meter.push(MeterChange {
                                            bar: mi as u32,
                                            signature: s,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    "direction" | "sound" => {
                        if let Some(dyn_node) =
                            el.descendants().find(|d| d.has_tag_name("dynamics"))
                        {
                            pending_dynamic = dyn_node
                                .children()
                                .filter(|c| c.is_element())
                                .find_map(|c| {
                                    accordo_domain::Dynamic::from_symbol(c.tag_name().name())
                                });
                        }
                        let sound = if el.has_tag_name("sound") {
                            Some(el)
                        } else {
                            child(el, "sound")
                        };
                        let offset: i64 = if el.has_tag_name("direction") {
                            num(el, "offset").unwrap_or(0)
                        } else {
                            0
                        };
                        if let (true, Some(bpm)) = (
                            first,
                            sound
                                .and_then(|s| s.attribute("tempo"))
                                .and_then(|t| t.parse::<f64>().ok()),
                        ) {
                            if (1.0..=1000.0).contains(&bpm) {
                                let at = Tick(measure_start + to_ticks(cursor + offset, divisions));
                                tempo.retain(|c| c.at != at);
                                tempo.push(TempoChange { at, bpm });
                            }
                        }
                    }
                    "backup" => cursor -= num::<i64>(el, "duration").unwrap_or(0),
                    "forward" => {
                        cursor += num::<i64>(el, "duration").unwrap_or(0);
                        max_cursor = max_cursor.max(cursor);
                    }
                    "note" => {
                        if child(el, "grace").is_some() || child(el, "cue").is_some() {
                            continue;
                        }
                        let dur: i64 = num(el, "duration").unwrap_or(0);
                        let is_chord = child(el, "chord").is_some();
                        let start = if is_chord {
                            last_start
                        } else {
                            measure_start + to_ticks(cursor, divisions)
                        };
                        if !is_chord {
                            last_start = start;
                            cursor += dur;
                            max_cursor = max_cursor.max(cursor);
                        }
                        if child(el, "rest").is_some() || dur <= 0 {
                            continue;
                        }
                        let written = if let Some(p) = child(el, "pitch") {
                            let step = text(p, "step").and_then(parse_step);
                            let alter = text(p, "alter")
                                .and_then(|a| a.parse::<f64>().ok())
                                .unwrap_or(0.0)
                                .round() as i8;
                            let octave: Option<i8> = num(p, "octave");
                            match (step, octave) {
                                (Some(s), Some(o)) => {
                                    SpelledPitch::new(s, alter.clamp(-2, 2), o).ok()
                                }
                                _ => None,
                            }
                        } else if let Some(u) = child(el, "unpitched") {
                            let sound = el
                                .children()
                                .find(|c| c.has_tag_name("instrument"))
                                .and_then(|c| c.attribute("id"))
                                .and_then(|id| drum_keys.get(id));
                            if let Some(&key) = sound {
                                Some(SpelledPitch::spell_midi(
                                    key,
                                    accordo_domain::KeySignature::new(
                                        0,
                                        accordo_domain::Mode::Major,
                                    )
                                    .expect("Do mayor"),
                                ))
                            } else {
                                match (
                                    text(u, "display-step").and_then(parse_step),
                                    num::<i8>(u, "display-octave"),
                                ) {
                                    (Some(s), Some(o)) => SpelledPitch::new(s, 0, o).ok(),
                                    _ => None,
                                }
                            }
                        } else {
                            None
                        };
                        let Some(written) = written else { continue };
                        let pitch = written.transpose(transposition).unwrap_or(written);
                        let ticks = to_ticks(dur, divisions).max(1);
                        let voice: u8 = text(el, "voice")
                            .and_then(|v| v.parse::<u8>().ok())
                            .unwrap_or(1);
                        let staff: u8 = text(el, "staff")
                            .and_then(|v| v.parse::<u8>().ok())
                            .unwrap_or(1)
                            .max(1)
                            - 1;
                        let ties: Vec<&str> = el
                            .children()
                            .filter(|c| c.has_tag_name("tie"))
                            .filter_map(|c| c.attribute("type"))
                            .collect();
                        let key = (staff, voice, pitch.midi());
                        if ties.contains(&"stop") {
                            if let Some(&idx) = open_ties.get(&key) {
                                if notes[idx].start.0 + notes[idx].duration.0 == start {
                                    notes[idx].duration.0 += ticks;
                                    if !ties.contains(&"start") {
                                        open_ties.remove(&key);
                                    }
                                    continue;
                                }
                            }
                        }
                        let mut note = NoteEvent::new(Tick(start), Tick(ticks), pitch)
                            .map_err(|e| InteropError::Midi(e.to_string()))?;
                        note.voice = ((voice.max(1) - 1) % 4) + 1;
                        if let Some(n) = child(el, "notations") {
                            if let Some(a) = child(n, "articulations") {
                                for c in a.children().filter(|c| c.is_element()) {
                                    let art = match c.tag_name().name() {
                                        "staccato" | "staccatissimo" => {
                                            Some(accordo_domain::Articulation::Staccato)
                                        }
                                        "accent" => Some(accordo_domain::Articulation::Accent),
                                        "tenuto" => Some(accordo_domain::Articulation::Tenuto),
                                        "strong-accent" => {
                                            Some(accordo_domain::Articulation::Marcato)
                                        }
                                        _ => None,
                                    };
                                    if let Some(art) = art {
                                        note.articulations.push(art);
                                    }
                                }
                            }
                            if child(n, "fermata").is_some() {
                                note.articulations
                                    .push(accordo_domain::Articulation::Fermata);
                            }
                        }
                        for l in el.children().filter(|c| c.has_tag_name("lyric")) {
                            // Sílaba que continúa: se guarda con guion final.
                            let hyphen = matches!(text(l, "syllabic"), Some("begin" | "middle"));
                            let verse: usize = l
                                .attribute("number")
                                .and_then(|n| n.parse().ok())
                                .filter(|&n| (1..=8).contains(&n))
                                .unwrap_or(1);
                            let syl = text(l, "text").filter(|t| !t.is_empty()).map(|t| {
                                if hyphen {
                                    format!("{t}-")
                                } else {
                                    t.to_owned()
                                }
                            });
                            if let Some(syl) = syl {
                                if verse == 1 {
                                    note.lyric = Some(syl);
                                } else {
                                    if note.more_verses.len() < verse - 1 {
                                        note.more_verses.resize(verse - 1, String::new());
                                    }
                                    note.more_verses[verse - 2] = syl;
                                }
                            }
                        }
                        let slur_marks: Vec<(&str, &str)> = child(el, "notations")
                            .map(|n| {
                                n.children()
                                    .filter(|c| c.has_tag_name("slur"))
                                    .map(|c| {
                                        (
                                            c.attribute("type").unwrap_or(""),
                                            c.attribute("number").unwrap_or("1"),
                                        )
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        for (_, no) in slur_marks.iter().filter(|(t, _)| *t == "stop") {
                            if let Some(from) = open_slurs.remove(*no) {
                                notes[from].slur_to = Some(note.id);
                            }
                        }
                        if !is_chord {
                            note.dynamic = pending_dynamic.take();
                        }
                        note.staff = staff.min(staves_count - 1);
                        notes.push(note);
                        for (_, no) in slur_marks.iter().filter(|(t, _)| *t == "start") {
                            open_slurs.insert(no.to_string(), notes.len() - 1);
                        }
                        if ties.contains(&"start") {
                            open_ties.insert(key, notes.len() - 1);
                        }
                    }
                    _ => {}
                }
            }
            let len = if max_cursor > 0 {
                to_ticks(max_cursor, divisions)
            } else {
                sig.bar_ticks()
            };
            measure_start += len;
        }

        let mut part = def.new_part();
        part.transposition = transposition;
        if !clefs.is_empty() {
            part.staves = (1..=staves_count.max(clefs.keys().copied().max().unwrap_or(1)))
                .map(|n| Staff {
                    clef: clefs.get(&n).copied().unwrap_or(Clef::TREBLE),
                    lines: 5,
                })
                .collect();
        }
        for n in notes {
            part.insert_note(n);
        }
        let track_name = if name.trim().is_empty() {
            def.name_es.to_string()
        } else {
            name
        };
        let mut track = Track::new_instrument(track_name, part);
        track.color = (tracks.len() % 8) as u8;
        tracks.push(track);
    }

    tempo.sort_by_key(|c| c.at);
    if tempo.first().is_none_or(|c| c.at != Tick(0)) {
        let bpm = tempo.first().map_or(120.0, |c| c.bpm);
        tempo.insert(0, TempoChange { at: Tick(0), bpm });
    }
    meter.sort_by_key(|m| m.bar);
    if meter.first().is_none_or(|m| m.bar != 0) {
        meter.insert(
            0,
            MeterChange {
                bar: 0,
                signature: TimeSignature::new(4, 4).expect("4/4"),
            },
        );
    }
    keys.sort_by_key(|k| k.at);
    if keys.first().is_none_or(|k| k.at != Tick(0)) {
        keys.insert(
            0,
            KeyChange {
                at: Tick(0),
                key: KeySignature::c_major(),
                confidence: None,
            },
        );
    }
    let creators: Vec<(String, String)> = root
        .descendants()
        .filter(|n| n.has_tag_name("creator"))
        .filter_map(|n| {
            let name = n.text()?.trim();
            (!name.is_empty() && name.len() <= 200).then(|| {
                (
                    n.attribute("type").unwrap_or("composer").to_owned(),
                    name.to_owned(),
                )
            })
        })
        .collect();
    Ok(ImportedScore {
        tempo,
        meter,
        keys,
        tracks,
        creators,
    })
}
