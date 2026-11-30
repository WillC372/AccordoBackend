use super::*;
use accordo_domain::{Mode, NoteEvent, Project, Tick, Track};

fn project_with(instrument: &str, notes: Vec<NoteEvent>) -> (Project, Track) {
    let mut p = Project::new("Prueba", 0).unwrap();
    let mut part = instruments::instrument(instrument).unwrap().new_part();
    for n in notes {
        part.insert_note(n);
    }
    let t = Track::new_instrument("Pista", part);
    p.tracks.push(t.clone());
    (p, t)
}

fn note(start: u64, dur: u64, step: Step, alter: i8, oct: i8) -> NoteEvent {
    NoteEvent::new(
        Tick(start),
        Tick(dur),
        SpelledPitch::new(step, alter, oct).unwrap(),
    )
    .unwrap()
}

/// Texto MEI del compás `n`.
fn measure(mei: &str, n: usize) -> &str {
    let start = mei.find(&format!(r#"<measure n="{n}""#)).unwrap();
    let end = mei[start..].find("</measure>").unwrap() + start;
    &mei[start..end]
}

fn count(hay: &str, needle: &str) -> usize {
    hay.matches(needle).count()
}

#[test]
fn quarter_note_and_rests_fill_the_measure() {
    let (p, t) = project_with("strings.violin", vec![note(0, 960, Step::G, 0, 4)]);
    let r = render_track(&p, &t).unwrap();
    assert_eq!(r.measure_bounds.len() - 1, MIN_MEASURES);
    let m1 = measure(&r.mei, 1);
    assert!(m1.contains(r#"pname="g" oct="4" dur="4""#), "{m1}");
    // Negra + silencio de negra + silencio de blanca (no puntillos raros).
    assert!(m1.contains(r#"<rest dur="4"/><rest dur="2"/>"#), "{m1}");
    assert!(measure(&r.mei, 2).contains("<mRest/>"));
}

#[test]
fn notes_crossing_the_barline_are_tied() {
    let (p, t) = project_with("strings.violin", vec![note(3 * 960, 1920, Step::A, 0, 4)]);
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    let m2 = measure(&r.mei, 2);
    assert!(m1.contains(r#"dur="4" tie="i""#), "{m1}");
    assert!(m2.contains(r#"dur="4" tie="t""#), "{m2}");
    assert!(m2.contains(r#"<rest dur="4"/><rest dur="2"/>"#), "{m2}");
    // Ambos fragmentos identifican la misma nota del modelo.
    let id = t.part.as_ref().unwrap().notes[0].id;
    assert_eq!(count(&r.mei, &id.simple().to_string()), 2);
}

#[test]
fn long_notes_use_dots_when_aligned() {
    let (p, t) = project_with(
        "strings.violin",
        vec![note(0, 1440, Step::C, 0, 5), note(1440, 480, Step::D, 0, 5)],
    );
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    assert!(m1.contains(r#"dur="4" dots="1""#), "{m1}");
    assert!(m1.contains(r#"pname="d" oct="5" dur="8""#), "{m1}");
}

#[test]
fn accidentals_follow_key_and_measure() {
    // Do mayor: Fa♯ Fa♯ en el mismo compás → solo la primera lleva alteración.
    let (p, t) = project_with(
        "strings.violin",
        vec![
            note(0, 960, Step::F, 1, 4),
            note(960, 960, Step::F, 1, 4),
            note(1920, 960, Step::F, 0, 4),
            note(3840, 960, Step::F, 1, 4),
        ],
    );
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    assert_eq!(count(m1, r#"accid="s""#), 1, "{m1}");
    assert_eq!(count(m1, r#"accid.ges="s""#), 1, "{m1}");
    assert_eq!(
        count(m1, r#"accid="n""#),
        1,
        "becuadro tras el sostenido: {m1}"
    );
    assert_eq!(
        count(measure(&r.mei, 2), r#"accid="s""#),
        1,
        "el compás nuevo reinicia"
    );

    // Sol mayor: el Fa♯ va en la armadura y el Fa natural lleva becuadro.
    let (mut p, t) = project_with(
        "strings.violin",
        vec![note(0, 960, Step::F, 1, 4), note(960, 960, Step::F, 0, 4)],
    );
    p.keys.set(accordo_domain::KeyChange {
        at: Tick(0),
        key: KeySignature::new(1, Mode::Major).unwrap(),
        confidence: None,
    });
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    assert!(r.mei.contains(r#"keysig="1s""#));
    assert!(
        m1.contains(r#"accid.ges="s""#) && m1.contains(r#"accid="n""#),
        "{m1}"
    );
}

#[test]
fn chords_and_voices() {
    let (p, t) = project_with(
        "keys.piano",
        vec![
            note(0, 960, Step::C, 0, 4),
            note(0, 960, Step::E, 0, 4),
            note(0, 960, Step::G, 0, 4),
            // Superpuesta con distinta duración → segunda voz.
            note(0, 1920, Step::C, 0, 5),
        ],
    );
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    assert!(m1.contains(r#"<chord dur="4">"#), "{m1}");
    assert_eq!(count(m1, r#"<layer n="2">"#), 1, "{m1}");
    assert!(
        r.mei.contains(r#"symbol="brace""#),
        "piano con dos pentagramas"
    );
    assert_eq!(count(&r.mei, r#"<staffDef n="#), 2);
}

#[test]
fn transposing_instruments_are_written_transposed() {
    // Clarinete en Si♭ en Do mayor de concierto: armadura Re mayor y Do5 escrito Re5.
    let (p, t) = project_with("woodwinds.clarinet_bb", vec![note(0, 960, Step::C, 0, 5)]);
    let r = render_track(&p, &t).unwrap();
    assert!(r.mei.contains(r#"keysig="2s""#), "{}", r.mei);
    assert!(measure(&r.mei, 1).contains(r#"pname="d" oct="5""#));
    // Guitarra: clave de sol octava baja y escrita una octava arriba.
    let (p, t) = project_with("strings.guitar", vec![note(0, 960, Step::E, 0, 2)]);
    let r = render_track(&p, &t).unwrap();
    assert!(r.mei.contains(r#"clef.dis="8" clef.dis.place="below""#));
    assert!(measure(&r.mei, 1).contains(r#"pname="e" oct="3""#));
}

#[test]
fn out_of_range_notes_are_marked() {
    // Do4 está por debajo del registro de la quena (Sol4).
    let (p, t) = project_with(
        "andean.quena",
        vec![note(0, 960, Step::C, 0, 4), note(960, 960, Step::G, 0, 4)],
    );
    let r = render_track(&p, &t).unwrap();
    assert_eq!(count(&r.mei, OUT_OF_RANGE_COLOR), 1);
}

#[test]
fn meter_changes_and_compound_rests() {
    let (mut p, t) = project_with("strings.violin", vec![note(0, 480, Step::B, 0, 4)]);
    p.meter.set(0, TimeSignature::new(6, 8).unwrap());
    p.meter.set(1, TimeSignature::new(3, 4).unwrap());
    let r = render_track(&p, &t).unwrap();
    assert_eq!(&r.measure_bounds[..3], &[0, 2880, 2880 + 2880]);
    let m1 = measure(&r.mei, 1);
    // Corchea + resto del 6/8 con silencios: ocho de corchea y negra con puntillo.
    assert!(
        m1.contains(r#"<rest dur="4"/><rest dur="4" dots="1"/>"#),
        "{m1}"
    );
    assert!(
        r.mei
            .contains(r#"<scoreDef meter.count="3" meter.unit="4">"#)
    );
}

#[test]
fn ids_roundtrip_and_xml_is_escaped() {
    let (mut p, t) = project_with("strings.viola", vec![note(0, 960, Step::C, 0, 4)]);
    p.title = "Huayno <tradicional> & \"variación\"".into();
    let r = render_track(&p, &t).unwrap();
    assert!(
        r.mei
            .contains("Huayno &lt;tradicional&gt; &amp; &quot;variación&quot;")
    );
    assert!(r.mei.contains(r#"clef.shape="C" clef.line="3""#));
    let id = t.part.as_ref().unwrap().notes[0].id;
    assert_eq!(
        note_id_from_xml_id(&format!("n{}_0", id.simple())),
        Some(id)
    );
    assert_eq!(note_id_from_xml_id("m3"), None);
    let empty = Track::new_audio("audio");
    assert!(render_track(&p, &empty).is_none());
}

#[test]
fn eighths_are_beamed_by_beat() {
    // 4/4: cuatro corcheas → dos grupos (uno por pulso); luego negra y silencio.
    let (p, t) = project_with(
        "strings.violin",
        vec![
            note(0, 480, Step::C, 0, 5),
            note(480, 480, Step::D, 0, 5),
            note(960, 480, Step::E, 0, 5),
            note(1440, 480, Step::F, 0, 5),
            note(1920, 960, Step::G, 0, 5),
        ],
    );
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    assert_eq!(count(m1, "<beam>"), 2, "{m1}");
    // Una corchea aislada no lleva barra.
    let (p, t) = project_with("strings.violin", vec![note(0, 480, Step::C, 0, 5)]);
    assert_eq!(count(&render_track(&p, &t).unwrap().mei, "<beam>"), 0);
}

#[test]
fn decompose_rules() {
    assert_eq!(decompose(0, 3840, 960, false, false), vec![("1", 0, 3840)]);
    // 4/4 tras una negra: silencio de negra + blanca (nunca blanca en el pulso 2).
    assert_eq!(
        decompose(960, 2880, 960, true, false),
        vec![("4", 0, 960), ("2", 0, 1920)]
    );
    // 3/4 tras una negra: dos silencios de negra.
    assert_eq!(
        decompose(960, 1920, 960, true, false),
        vec![("4", 0, 960), ("4", 0, 960)]
    );
    // 6/8: negra con puntillo en el pulso.
    assert_eq!(decompose(0, 1440, 1440, true, true), vec![("4", 1, 1440)]);
    // Las notas sí usan negra con puntillo en tiempo simple.
    assert_eq!(decompose(0, 1440, 960, false, false), vec![("4", 1, 1440)]);
    // Duraciones no representables: se descompone y se descarta lo menor a 1/128.
    let parts = decompose(0, 1000, 960, false, false);
    assert_eq!(parts.iter().map(|p| p.2).sum::<u64>(), 990);
}

#[test]
fn articulations_dynamics_and_lyrics() {
    use accordo_domain::{Articulation, Dynamic};
    let mut a = note(0, 960, Step::C, 0, 5);
    a.articulations = vec![
        Articulation::Staccato,
        Articulation::Accent,
        Articulation::Fermata,
    ];
    a.dynamic = Some(Dynamic::Mf);
    a.lyric = Some("Ca<n>".into());
    // Nota larga ligada: las marcas solo van en el primer fragmento.
    let mut b = note(3 * 960, 1920, Step::D, 0, 5);
    b.articulations = vec![Articulation::Tenuto];
    let (p, t) = project_with("strings.violin", vec![a.clone(), b]);
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    assert!(m1.contains(r#"<artic artic="stacc acc"/>"#), "{m1}");
    assert!(
        m1.contains(r#"<verse n="1"><syl>Ca&lt;n&gt;</syl></verse>"#),
        "{m1}"
    );
    assert!(
        m1.contains(&format!(
            r##"<dynam staff="1" startid="#n{}_0">mf</dynam>"##,
            a.id.simple()
        )),
        "{m1}"
    );
    assert!(m1.contains(r#"<fermata staff="1""#), "{m1}");
    assert_eq!(
        count(&r.mei, r#"artic="ten""#),
        1,
        "tenuto solo en el primer fragmento"
    );
}

#[test]
fn slurs_and_hyphenated_syllables() {
    let mut a = note(0, 960, Step::C, 0, 5);
    let b = note(960, 960, Step::D, 0, 5);
    let mut c = note(3840, 960, Step::E, 0, 5);
    a.slur_to = Some(c.id);
    a.lyric = Some("Can-".into());
    let mut b2 = b.clone();
    b2.lyric = Some("ta-".into());
    c.lyric = Some("ré".into());
    let (p, t) = project_with("strings.violin", vec![a.clone(), b2, c.clone()]);
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    // La ligadura empieza en el compás 1 y termina en la nota del compás 2.
    assert!(
        m1.contains(&format!(
            r##"<slur staff="1" startid="#n{}_0" endid="#n{}_0"/>"##,
            a.id.simple(),
            c.id.simple()
        )),
        "{m1}"
    );
    assert!(m1.contains(r#"<syl wordpos="i" con="d">Can</syl>"#), "{m1}");
    assert!(m1.contains(r#"<syl wordpos="m" con="d">ta</syl>"#), "{m1}");
    // La palabra continúa en el compás siguiente.
    assert!(measure(&r.mei, 2).contains(r#"<syl wordpos="t">ré</syl>"#));
    // Una ligadura hacia una nota que ya no existe se ignora.
    let mut lone = note(0, 960, Step::C, 0, 5);
    lone.slur_to = Some(uuid::Uuid::new_v4());
    let (p, t) = project_with("strings.violin", vec![lone]);
    assert!(!render_track(&p, &t).unwrap().mei.contains("<slur"));
}

#[test]
fn triplets_are_detected_and_written() {
    // 4/4: corcheas de tresillo en el pulso 1, negra, y negras de tresillo en
    // la segunda mitad; compás 2: tresillo con silencio en medio.
    let (p, t) = project_with(
        "strings.violin",
        vec![
            note(0, 320, Step::C, 0, 5),
            note(320, 320, Step::D, 0, 5),
            note(640, 320, Step::E, 0, 5),
            note(960, 960, Step::F, 0, 5),
            note(1920, 640, Step::G, 0, 5),
            note(2560, 640, Step::A, 0, 5),
            note(3200, 640, Step::B, 0, 5),
            note(3840, 320, Step::C, 0, 5),
            note(4480, 320, Step::E, 0, 5),
        ],
    );
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    assert_eq!(count(m1, r#"<tuplet num="3" numbase="2">"#), 2, "{m1}");
    assert_eq!(count(m1, "</tuplet>"), 2, "{m1}");
    // Primer tresillo: tres corcheas con barra dentro del tresillo.
    let first = &m1[m1.find("<tuplet").unwrap()..m1.find("</tuplet>").unwrap()];
    assert_eq!(count(first, r#"dur="8""#), 3, "{first}");
    assert!(
        first.contains("<beam>") && first.contains("</beam>"),
        "{first}"
    );
    // Segundo: tres negras.
    let second_start = m1.rfind("<tuplet").unwrap();
    let second = &m1[second_start..m1.rfind("</tuplet>").unwrap()];
    assert_eq!(count(second, r#"dur="4""#), 3, "{second}");
    // Compás 2: nota, silencio y nota de tresillo; luego el resto del compás.
    let m2 = measure(&r.mei, 2);
    let t2 = &m2[m2.find("<tuplet").unwrap()..m2.find("</tuplet>").unwrap()];
    assert!(t2.contains(r#"<rest dur="8"/>"#), "{t2}");
    assert_eq!(count(t2, r#"dur="8""#), 3, "{t2}");
    // La disposición conserva las duraciones reales.
    let layout = layout_track(&p, &t).unwrap();
    for m in &layout.measures {
        for staff in &m.staves {
            for layer in staff.iter().filter(|l| !l.whole_rest) {
                assert_eq!(
                    layer.events.iter().map(|e| e.ticks).sum::<u64>(),
                    m.end - m.start
                );
            }
        }
    }
}

#[test]
fn sixteenth_triplets_use_half_beat_brackets() {
    // Tres semicorcheas de tresillo y una corchea normal en el mismo pulso.
    let (p, t) = project_with(
        "strings.violin",
        vec![
            note(0, 160, Step::C, 0, 5),
            note(160, 160, Step::D, 0, 5),
            note(320, 160, Step::E, 0, 5),
            note(480, 480, Step::F, 0, 5),
        ]
        .into_iter()
        .collect(),
    );
    let m1 = measure(&render_track(&p, &t).unwrap().mei, 1).to_owned();
    let tup = &m1[m1.find("<tuplet").unwrap()..m1.find("</tuplet>").unwrap()];
    assert_eq!(count(tup, r#"dur="16""#), 3, "{m1}");
    // La corchea queda fuera del tresillo y sin puntillo.
    let after = &m1[m1.find("</tuplet>").unwrap()..];
    assert!(after.contains(r#"pname="f" oct="5" dur="8""#), "{m1}");
    assert!(!m1.contains("dots="), "{m1}");
}

#[test]
fn binary_rhythms_have_no_tuplets() {
    let (p, t) = project_with(
        "strings.violin",
        vec![
            note(0, 480, Step::C, 0, 5),
            note(480, 240, Step::D, 0, 5),
            note(720, 240, Step::E, 0, 5),
        ],
    );
    assert!(!render_track(&p, &t).unwrap().mei.contains("<tuplet"));
}

#[test]
fn multiple_verses_are_engraved_independently() {
    let mut a = note(0, 960, Step::C, 0, 5);
    let mut b = note(960, 960, Step::D, 0, 5);
    a.lyric = Some("Can-".into());
    b.lyric = Some("to".into());
    // Estrofa 2 en la segunda nota solamente; estrofa 3 en la primera.
    a.more_verses = vec![String::new(), "Sol".into()];
    b.more_verses = vec!["mar".into()];
    let (p, t) = project_with("strings.violin", vec![a, b]);
    let m1 = measure(&render_track(&p, &t).unwrap().mei, 1).to_owned();
    assert!(
        m1.contains(r#"<verse n="1"><syl wordpos="i" con="d">Can</syl></verse>"#),
        "{m1}"
    );
    assert!(
        m1.contains(r#"<verse n="3"><syl>Sol</syl></verse>"#),
        "{m1}"
    );
    assert!(
        m1.contains(r#"<verse n="2"><syl>mar</syl></verse>"#),
        "{m1}"
    );
    assert!(
        m1.contains(r#"<verse n="1"><syl wordpos="t">to</syl></verse>"#),
        "{m1}"
    );
    assert_eq!(count(&m1, r#"<verse n="2">"#), 1);
}

#[test]
fn duplets_and_quadruplets_in_compound_meter() {
    // 6/8: dosillo en el primer pulso, cuatrillo en el segundo.
    let (mut p, t) = project_with(
        "strings.violin",
        vec![
            note(0, 720, Step::C, 0, 5),
            note(720, 720, Step::D, 0, 5),
            note(1440, 360, Step::E, 0, 5),
            note(1800, 360, Step::F, 0, 5),
            note(2160, 360, Step::G, 0, 5),
            note(2520, 360, Step::A, 0, 5),
        ],
    );
    p.meter.set(0, TimeSignature::new(6, 8).unwrap());
    let r = render_track(&p, &t).unwrap();
    let m1 = measure(&r.mei, 1);
    assert!(m1.contains(r#"<tuplet num="2" numbase="3">"#), "{m1}");
    assert!(m1.contains(r#"<tuplet num="4" numbase="3">"#), "{m1}");
    assert_eq!(count(m1, r#"dur="8""#), 6, "{m1}");
    assert!(!m1.contains("dots="), "{m1}");
    // Negra con puntillo en el segundo pulso: una sola figura.
    let (mut p2, t2) = project_with("strings.violin", vec![note(1440, 1440, Step::G, 0, 5)]);
    p2.meter.set(0, TimeSignature::new(6, 8).unwrap());
    let m = measure(&render_track(&p2, &t2).unwrap().mei, 1).to_owned();
    assert!(m.contains(r#"pname="g" oct="5" dur="4" dots="1"/>"#), "{m}");
    assert!(!m.contains("tie="), "{m}");
    // Ritmos naturales de 6/8 (negra + corchea, corcheas) sin valoraciones especiales.
    let (mut p, t) = project_with(
        "strings.violin",
        vec![
            note(0, 960, Step::C, 0, 5),
            note(960, 480, Step::D, 0, 5),
            note(1440, 720, Step::E, 0, 5),
            note(2160, 240, Step::F, 0, 5),
            note(2400, 480, Step::G, 0, 5),
        ],
    );
    p.meter.set(0, TimeSignature::new(6, 8).unwrap());
    assert!(!render_track(&p, &t).unwrap().mei.contains("<tuplet"));
}

#[test]
fn drums_are_written_in_drum_staff_positions() {
    // Bombo (36), caja (38) y platillo cerrado (42) a la vez.
    let (p, t) = project_with(
        "percussion.drums",
        vec![
            note(0, 480, Step::C, 0, 2),
            note(0, 480, Step::D, 0, 2),
            note(0, 480, Step::F, 1, 2),
        ],
    );
    let m1 = measure(&render_track(&p, &t).unwrap().mei, 1).to_owned();
    assert!(m1.contains(r#"pname="f" oct="4""#), "{m1}");
    assert!(m1.contains(r#"pname="c" oct="5""#), "{m1}");
    assert!(
        m1.contains(r#"pname="g" oct="5""#) && m1.contains(r#"head.shape="x""#),
        "{m1}"
    );
    assert!(!m1.contains("oct=\"2\""), "{m1}");
    let xml = musicxml::export_project(&p).unwrap();
    assert!(xml.contains("<midi-unpitched>37</midi-unpitched>"), "{xml}");
    assert!(xml.contains("<notehead>x</notehead>"));
    assert!(xml.contains("<display-step>F</display-step><display-octave>4</display-octave>"));
}
