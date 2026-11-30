//! Exportación a MusicXML 4.0 (partwise), desde la misma disposición que el MEI.
//!
//! Se exportan todas las pistas de instrumento como partes. Las alturas son
//! las escritas y cada parte lleva su `<transpose>`, como espera MuseScore,
//! Finale, Sibelius o Dorico. Los créditos del proyecto se escriben como
//! `<creator>` según su rol.

use std::fmt::Write as _;

use accordo_domain::{Articulation, ClefSign, Mode, Project, Role, instruments};

use super::{Accidental, BeamRole, LaidEvent, TieRole, layout_track, xml_escape};

fn note_type(dur: &str) -> &'static str {
    match dur {
        "1" => "whole",
        "2" => "half",
        "4" => "quarter",
        "8" => "eighth",
        "16" => "16th",
        "32" => "32nd",
        "64" => "64th",
        _ => "128th",
    }
}

fn accidental_name(alter: i8) -> &'static str {
    match alter {
        -2 => "flat-flat",
        -1 => "flat",
        1 => "sharp",
        2 => "double-sharp",
        _ => "natural",
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Major => "major",
        Mode::Minor => "minor",
        Mode::Dorian => "dorian",
        Mode::Phrygian => "phrygian",
        Mode::Lydian => "lydian",
        Mode::Mixolydian => "mixolydian",
        Mode::Locrian => "locrian",
    }
}

/// Exporta el proyecto a MusicXML. Devuelve `None` si no hay pistas de instrumento.
pub fn export_project(project: &Project) -> Option<String> {
    let layouts: Vec<_> = project
        .tracks
        .iter()
        .filter_map(|t| layout_track(project, t).map(|l| (t, l)))
        .collect();
    if layouts.is_empty() {
        return None;
    }
    // Compases: los de las partes y, además, los necesarios para incluir todos
    // los cambios de tempo, compás y tonalidad del proyecto.
    let bar_of = |tick: u64| {
        let mut b = 0u32;
        while project.meter.bar_start(b + 1).0 <= tick {
            b += 1;
        }
        b as usize
    };
    let last_change = project
        .tempo
        .changes()
        .iter()
        .map(|c| bar_of(c.at.0))
        .chain(project.keys.changes().iter().map(|c| bar_of(c.at.0)))
        .chain(project.meter.changes().iter().map(|c| c.bar as usize))
        .max()
        .unwrap_or(0);
    let measures = layouts
        .iter()
        .map(|(_, l)| l.measures.len())
        .max()
        .unwrap_or(0)
        .max(last_change + 1);
    let written_key = |part: &accordo_domain::Part, tick: u64| {
        let key = project.keys.key_at(accordo_domain::Tick(tick));
        key.transpose(part.transposition.inverse().respell_for_key(key))
            .unwrap_or(key)
    };

    let mut x = String::with_capacity(16 * 1024);
    x.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>"#);
    x.push_str(r#"<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">"#);
    x.push_str(r#"<score-partwise version="4.0">"#);
    let _ = write!(
        x,
        "<work><work-title>{}</work-title></work><identification>",
        xml_escape(&project.title)
    );
    for c in &project.contributors {
        let kind = match c.role {
            Role::Composer => "composer",
            Role::Lyricist => "lyricist",
            Role::Arranger => "arranger",
            Role::Transcriber => "transcriber",
            _ => continue,
        };
        let _ = write!(
            x,
            r#"<creator type="{kind}">{}</creator>"#,
            xml_escape(&c.name)
        );
    }
    x.push_str("<encoding><software>ACCORDO</software></encoding></identification><part-list>");
    for (i, (track, layout)) in layouts.iter().enumerate() {
        let id = i + 1;
        let program = layout.def.map_or(0, |d| d.gm_program) + 1;
        let channel = if layout
            .def
            .is_some_and(|d| d.family == instruments::Family::Percussion)
        {
            10
        } else {
            (i % 15) + 1 + usize::from(i % 15 >= 9)
        };
        // Partes de percusión: un instrumento por sonido General MIDI.
        let mut drum_keys: Vec<u8> = if layout.is_percussion_staff(0) {
            layout.part.notes.iter().map(|n| n.pitch.midi()).collect()
        } else {
            Vec::new()
        };
        drum_keys.sort_unstable();
        drum_keys.dedup();
        if drum_keys.is_empty() {
            let _ = write!(
                x,
                r#"<score-part id="P{id}"><part-name>{}</part-name><score-instrument id="P{id}-I1"><instrument-name>{}</instrument-name></score-instrument><midi-instrument id="P{id}-I1"><midi-channel>{channel}</midi-channel><midi-program>{program}</midi-program></midi-instrument></score-part>"#,
                xml_escape(&track.name),
                xml_escape(layout.def.map_or(track.name.as_str(), |d| d.name_es)),
            );
        } else {
            let _ = write!(
                x,
                r#"<score-part id="P{id}"><part-name>{}</part-name>"#,
                xml_escape(&track.name)
            );
            for k in &drum_keys {
                let _ = write!(
                    x,
                    r#"<score-instrument id="P{id}-I{k}"><instrument-name>GM {k}</instrument-name></score-instrument>"#
                );
            }
            for k in &drum_keys {
                let _ = write!(
                    x,
                    r#"<midi-instrument id="P{id}-I{k}"><midi-channel>10</midi-channel><midi-unpitched>{}</midi-unpitched></midi-instrument>"#,
                    k + 1
                );
            }
            x.push_str("</score-part>");
        }
    }
    x.push_str("</part-list>");

    for (i, (_, layout)) in layouts.iter().enumerate() {
        // Números de ligadura de expresión (1..6, rotando), por nota final.
        let mut slur_numbers = std::collections::HashMap::new();
        let mut next = 0u8;
        for n in &layout.part.notes {
            if let Some(to) = n.slur_to {
                slur_numbers.insert(to, next % 6 + 1);
                next += 1;
            }
        }
        let _ = write!(x, r#"<part id="P{}">"#, i + 1);
        let part = layout.part;
        let staff_count = part.staves.len().max(1);
        for m in 0..measures {
            let _ = write!(x, r#"<measure number="{}">"#, m + 1);
            let (start, end) = (
                project.meter.bar_start(m as u32).0,
                project.meter.bar_start(m as u32 + 1).0,
            );
            let laid = layout.measures.get(m);
            let sig = project.meter.signature_at_bar(m as u32);
            let sig_changed = m == 0 || project.meter.signature_at_bar(m as u32 - 1) != sig;
            let wkey = written_key(part, start);
            let key_changed =
                m == 0 || written_key(part, project.meter.bar_start(m as u32 - 1).0) != wkey;
            if m == 0 || sig_changed || key_changed {
                x.push_str("<attributes>");
                if m == 0 {
                    let _ = write!(x, "<divisions>{}</divisions>", accordo_domain::PPQ);
                }
                if key_changed {
                    let fifths = if layout.is_percussion_staff(0) {
                        0
                    } else {
                        wkey.fifths
                    };
                    let _ = write!(
                        x,
                        "<key><fifths>{fifths}</fifths><mode>{}</mode></key>",
                        mode_name(wkey.mode)
                    );
                }
                if sig_changed {
                    let _ = write!(
                        x,
                        "<time><beats>{}</beats><beat-type>{}</beat-type></time>",
                        sig.numerator, sig.denominator
                    );
                }
                if m == 0 {
                    if staff_count > 1 {
                        let _ = write!(x, "<staves>{staff_count}</staves>");
                    }
                    for (s, staff) in part.staves.iter().enumerate() {
                        let c = staff.clef;
                        let (sign, line) = match c.sign {
                            ClefSign::G => ("G", 2),
                            ClefSign::F => ("F", c.line),
                            ClefSign::C => ("C", c.line),
                            ClefSign::Percussion => ("percussion", 0),
                            ClefSign::Tab => ("TAB", 5),
                        };
                        let _ = write!(x, r#"<clef number="{}"><sign>{sign}</sign>"#, s + 1);
                        if line > 0 {
                            let _ = write!(x, "<line>{line}</line>");
                        }
                        if c.octave_shift != 0 {
                            let _ = write!(
                                x,
                                "<clef-octave-change>{}</clef-octave-change>",
                                c.octave_shift
                            );
                        }
                        x.push_str("</clef>");
                    }
                    let t = part.transposition;
                    if t.semitones != 0 {
                        // Octavas completas truncando hacia cero (convención: −2 → 0 octavas, −14 → −1).
                        let oct = t.semitones / 12;
                        let _ = write!(
                            x,
                            "<transpose><diatonic>{}</diatonic><chromatic>{}</chromatic>{}</transpose>",
                            t.steps - 7 * oct,
                            t.semitones - 12 * oct,
                            if oct != 0 {
                                format!("<octave-change>{oct}</octave-change>")
                            } else {
                                String::new()
                            }
                        );
                    }
                }
                x.push_str("</attributes>");
            }
            // Indicaciones de tempo que caen en este compás.
            if i == 0 {
                for c in project
                    .tempo
                    .changes()
                    .iter()
                    .filter(|c| c.at.0 >= start && c.at.0 < end)
                {
                    let bpm = (c.bpm * 100.0).round() / 100.0;
                    let _ = write!(
                        x,
                        r#"<direction placement="above"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>{bpm}</per-minute></metronome></direction-type>{}<sound tempo="{bpm}"/></direction>"#,
                        if c.at.0 > start {
                            format!("<offset>{}</offset>", c.at.0 - start)
                        } else {
                            String::new()
                        }
                    );
                }
            }
            let measure_len = end - start;
            let mut first_voice = true;
            match laid {
                Some(l) => {
                    for (s, layers) in l.staves.iter().enumerate() {
                        for layer in layers {
                            if !first_voice {
                                let _ = write!(
                                    x,
                                    "<backup><duration>{measure_len}</duration></backup>"
                                );
                            }
                            first_voice = false;
                            let voice = s * 4 + layer.n;
                            if layer.whole_rest {
                                let _ = write!(
                                    x,
                                    r#"<note><rest measure="yes"/><duration>{measure_len}</duration><voice>{voice}</voice><staff>{}</staff></note>"#,
                                    s + 1
                                );
                            }
                            for (ei, e) in layer.events.iter().enumerate() {
                                let tuplet = e.tuplet.map(|t| {
                                    let prev =
                                        ei.checked_sub(1).and_then(|i| layer.events[i].tuplet);
                                    let next = layer.events.get(ei + 1).and_then(|n| n.tuplet);
                                    (t, prev != Some(t), next != Some(t))
                                });
                                if let Some(d) = e.dynamic {
                                    let _ = write!(
                                        x,
                                        r#"<direction placement="below"><direction-type><dynamics><{0}/></dynamics></direction-type><voice>{voice}</voice><staff>{1}</staff></direction>"#,
                                        d.symbol(),
                                        s + 1
                                    );
                                }
                                write_event(
                                    &mut x,
                                    e,
                                    &EventCtx {
                                        voice,
                                        staff: s + 1,
                                        unpitched: layout.is_percussion_staff(s),
                                        slur_numbers: &slur_numbers,
                                        tuplet,
                                        part_id: i + 1,
                                    },
                                );
                            }
                        }
                    }
                }
                None => {
                    for s in 0..staff_count {
                        if s > 0 {
                            let _ =
                                write!(x, "<backup><duration>{measure_len}</duration></backup>");
                        }
                        let _ = write!(
                            x,
                            r#"<note><rest measure="yes"/><duration>{measure_len}</duration><voice>{}</voice><staff>{}</staff></note>"#,
                            s * 4 + 1,
                            s + 1
                        );
                    }
                }
            }
            x.push_str("</measure>");
        }
        x.push_str("</part>");
    }
    x.push_str("</score-partwise>");
    Some(x)
}

/// Contexto de una figura dentro de la parte.
struct EventCtx<'a> {
    voice: usize,
    staff: usize,
    unpitched: bool,
    slur_numbers: &'a std::collections::HashMap<uuid::Uuid, u8>,
    /// Valoración especial: (proporción, empieza aquí, termina aquí).
    tuplet: Option<(super::TupletRef, bool, bool)>,
    part_id: usize,
}

fn write_event(x: &mut String, e: &LaidEvent, ctx: &EventCtx) {
    let EventCtx {
        voice,
        staff,
        unpitched,
        slur_numbers,
        tuplet,
        part_id,
    } = *ctx;
    let dots = "<dot/>".repeat(e.dots as usize);
    let time_mod = match tuplet {
        Some((t, ..)) => format!(
            "<time-modification><actual-notes>{}</actual-notes><normal-notes>{}</normal-notes></time-modification>",
            t.num, t.numbase
        ),
        None => String::new(),
    };
    let time_mod = time_mod.as_str();
    let mut tuplet_marks = String::new();
    if let Some((_, start, stop)) = tuplet {
        if start {
            tuplet_marks.push_str(r#"<tuplet type="start" bracket="yes"/>"#);
        }
        if stop {
            tuplet_marks.push_str(r#"<tuplet type="stop"/>"#);
        }
    }
    if e.notes.is_empty() {
        let notations = if tuplet_marks.is_empty() {
            String::new()
        } else {
            format!("<notations>{tuplet_marks}</notations>")
        };
        let _ = write!(
            x,
            "<note><rest/><duration>{}</duration><voice>{voice}</voice><type>{}</type>{dots}{time_mod}<staff>{staff}</staff>{notations}</note>",
            e.ticks,
            note_type(e.dur)
        );
        return;
    }
    for (i, n) in e.notes.iter().enumerate() {
        let color = if n.out_of_range {
            format!(r#" color="{}""#, super::OUT_OF_RANGE_COLOR)
        } else {
            String::new()
        };
        let _ = write!(x, "<note{color}>");
        if i > 0 {
            x.push_str("<chord/>");
        }
        let w = n.written;
        let step = ["C", "D", "E", "F", "G", "A", "B"][w.step as usize];
        if unpitched {
            let _ = write!(
                x,
                "<unpitched><display-step>{step}</display-step><display-octave>{}</display-octave></unpitched>",
                w.octave
            );
        } else {
            let _ = write!(x, "<pitch><step>{step}</step>");
            if w.alter != 0 {
                let _ = write!(x, "<alter>{}</alter>", w.alter);
            }
            let _ = write!(x, "<octave>{}</octave></pitch>", w.octave);
        }
        let _ = write!(x, "<duration>{}</duration>", e.ticks);
        let (stop, start) = match n.tie {
            Some(TieRole::Start) => (false, true),
            Some(TieRole::Middle) => (true, true),
            Some(TieRole::End) => (true, false),
            None => (false, false),
        };
        if stop {
            x.push_str(r#"<tie type="stop"/>"#);
        }
        if start {
            x.push_str(r#"<tie type="start"/>"#);
        }
        if let Some((key, _)) = n.drum {
            let _ = write!(x, r#"<instrument id="P{part_id}-I{key}"/>"#);
        }
        let _ = write!(
            x,
            "<voice>{voice}</voice><type>{}</type>{dots}",
            note_type(e.dur)
        );
        if let Accidental::Shown(a) = n.accidental {
            let _ = write!(x, "<accidental>{}</accidental>", accidental_name(a));
        }
        x.push_str(time_mod);
        if n.drum.is_some_and(|d| d.1) {
            x.push_str("<notehead>x</notehead>");
        }
        let _ = write!(x, "<staff>{staff}</staff>");
        if i == 0 {
            if let Some(b) = e.beam {
                let role = match b {
                    BeamRole::Begin => "begin",
                    BeamRole::Continue => "continue",
                    BeamRole::End => "end",
                };
                let _ = write!(x, r#"<beam number="1">{role}</beam>"#);
            }
        }
        let marks: Vec<&str> = if i == 0 {
            e.articulations
                .iter()
                .filter_map(|a| match a {
                    Articulation::Staccato => Some("<staccato/>"),
                    Articulation::Accent => Some("<accent/>"),
                    Articulation::Tenuto => Some("<tenuto/>"),
                    Articulation::Marcato => Some("<strong-accent/>"),
                    Articulation::Fermata => None,
                })
                .collect()
        } else {
            Vec::new()
        };
        let fermata = i == 0 && e.articulations.contains(&Articulation::Fermata);
        let mut slurs = String::new();
        if n.offset == 0 {
            if let Some(no) = slur_numbers.get(&n.id) {
                let _ = write!(slurs, r#"<slur type="stop" number="{no}"/>"#);
            }
        }
        if i == 0 {
            for end in &e.slurs {
                if let Some(no) = slur_numbers.get(end) {
                    let _ = write!(slurs, r#"<slur type="start" number="{no}"/>"#);
                }
            }
        }
        let tuplet_here = if i == 0 { tuplet_marks.as_str() } else { "" };
        if stop
            || start
            || !marks.is_empty()
            || fermata
            || !slurs.is_empty()
            || !tuplet_here.is_empty()
        {
            x.push_str("<notations>");
            x.push_str(&slurs);
            x.push_str(tuplet_here);
            if stop {
                x.push_str(r#"<tied type="stop"/>"#);
            }
            if start {
                x.push_str(r#"<tied type="start"/>"#);
            }
            if !marks.is_empty() {
                let _ = write!(x, "<articulations>{}</articulations>", marks.concat());
            }
            if fermata {
                x.push_str("<fermata/>");
            }
            x.push_str("</notations>");
        }
        if i == 0 {
            for (v, syl) in e.lyrics.iter().enumerate() {
                let Some(syl) = syl else { continue };
                let _ = write!(
                    x,
                    r#"<lyric number="{}"><syllabic>{}</syllabic><text>{}</text></lyric>"#,
                    v + 1,
                    syl.syllabic,
                    xml_escape(&syl.text)
                );
            }
        }
        x.push_str("</note>");
    }
}
