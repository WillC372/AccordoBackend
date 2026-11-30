use super::*;
use accordo_domain::Step;

fn note(start: u64, dur: u64, step: Step, alter: i8, oct: i8) -> NoteEvent {
    NoteEvent::new(
        Tick(start),
        Tick(dur),
        SpelledPitch::new(step, alter, oct).unwrap(),
    )
    .unwrap()
}

fn sample_project() -> Project {
    let mut p = Project::new("Huayno", 0).unwrap();
    p.tempo.set(Tick(0), 96.0).unwrap();
    p.tempo.set(Tick(7680), 120.0).unwrap();
    p.meter.set(0, TimeSignature::new(2, 4).unwrap());
    p.meter.set(4, TimeSignature::new(6, 8).unwrap());
    p.keys.set(KeyChange {
        at: Tick(0),
        key: KeySignature::new(-3, Mode::Minor).unwrap(),
        confidence: None,
    });
    let mut quena = instruments::instrument("andean.quena").unwrap().new_part();
    for n in [
        note(0, 480, Step::G, 0, 5),
        note(480, 480, Step::A, -1, 5),
        note(960, 960, Step::B, -1, 5),
    ] {
        quena.insert_note(n);
    }
    quena.notes[0].articulations = vec![
        accordo_domain::Articulation::Staccato,
        accordo_domain::Articulation::Fermata,
    ];
    quena.notes[0].dynamic = Some(accordo_domain::Dynamic::P);
    quena.notes[0].lyric = Some("Huay-".into());
    quena.notes[1].lyric = Some("no".into());
    quena.notes[0].more_verses = vec!["Can-".into()];
    quena.notes[1].more_verses = vec!["to".into()];
    quena.notes[0].slur_to = Some(quena.notes[2].id);
    let mut piano = instruments::instrument("keys.piano").unwrap().new_part();
    piano.insert_note(note(0, 1920, Step::C, 0, 3));
    piano.insert_note(note(0, 1920, Step::E, -1, 4));
    let mut drums = instruments::instrument("percussion.drums")
        .unwrap()
        .new_part();
    drums.insert_note(note(0, 120, Step::C, 0, 2));
    p.tracks = vec![
        Track::new_instrument("Quena", quena),
        Track::new_instrument("Piano", piano),
        Track::new_instrument("Batería", drums),
        Track::new_audio("Audio"),
    ];
    p
}

#[test]
fn export_import_roundtrip() {
    let p = sample_project();
    let bytes = export_midi(&p).unwrap();
    let imported = import_midi(&bytes).unwrap();

    assert_eq!(imported.tempo.len(), 2);
    assert!((imported.tempo[0].bpm - 96.0).abs() < 0.01);
    assert_eq!(imported.tempo[1].at, Tick(7680));
    assert_eq!(
        imported.meter,
        vec![
            MeterChange {
                bar: 0,
                signature: TimeSignature::new(2, 4).unwrap()
            },
            MeterChange {
                bar: 4,
                signature: TimeSignature::new(6, 8).unwrap()
            },
        ]
    );
    assert_eq!(
        imported.keys[0].key,
        KeySignature::new(-3, Mode::Minor).unwrap()
    );

    // La pista de audio no se exporta; quedan 3 pistas.
    assert_eq!(imported.tracks.len(), 3);
    let quena = &imported.tracks[0];
    assert_eq!(quena.name, "Quena");
    let notes = &quena.part.as_ref().unwrap().notes;
    let got: Vec<(u64, u64, String)> = notes
        .iter()
        .map(|n| (n.start.0, n.duration.0, n.pitch.to_string()))
        .collect();
    // Deletreo reconstruido por la tonalidad (Do menor): La♭ y Si♭, no Sol♯ ni La♯.
    assert_eq!(
        got,
        vec![
            (0, 480, "G5".into()),
            (480, 480, "Ab5".into()),
            (960, 960, "Bb5".into())
        ]
    );
    // Programa 75 (flauta de pan): el único instrumento del catálogo con ese programa es la quena.
    assert_eq!(quena.part.as_ref().unwrap().instrument_id, "andean.quena");

    let piano = imported.tracks[1].part.as_ref().unwrap();
    assert_eq!(piano.instrument_id, "keys.piano");
    let bass = piano.notes.iter().find(|n| n.pitch.midi() == 48).unwrap();
    assert_eq!(
        bass.staff, 1,
        "las notas graves del piano van al pentagrama de fa"
    );
    assert_eq!(
        imported.tracks[2].part.as_ref().unwrap().instrument_id,
        "percussion.drums"
    );
}

#[test]
fn type0_file_is_split_by_channel_and_velocity_zero_ends_notes() {
    let mut smf = Smf::new(Header::new(
        Format::SingleTrack,
        Timing::Metrical(u15::new(480)),
    ));
    let on = |ch: u8, key: u8, vel: u8| TrackEventKind::Midi {
        channel: u4::new(ch),
        message: MidiMessage::NoteOn {
            key: u7::new(key),
            vel: u7::new(vel),
        },
    };
    smf.tracks.push(vec![
        TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Midi {
                channel: u4::new(1),
                message: MidiMessage::ProgramChange {
                    program: u7::new(40),
                },
            },
        },
        TrackEvent {
            delta: u28::new(0),
            kind: on(0, 60, 90),
        },
        TrackEvent {
            delta: u28::new(0),
            kind: on(1, 67, 70),
        },
        TrackEvent {
            delta: u28::new(480),
            kind: on(0, 60, 0),
        },
        TrackEvent {
            delta: u28::new(480),
            kind: on(1, 67, 0),
        },
        TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        },
    ]);
    let mut bytes = Vec::new();
    smf.write_std(&mut bytes).unwrap();
    let imported = import_midi(&bytes).unwrap();
    assert_eq!(imported.tracks.len(), 2);
    let first = &imported.tracks[0].part.as_ref().unwrap().notes[0];
    // 480 tics del archivo = una negra = 960 tics de ACCORDO.
    assert_eq!(
        (first.start.0, first.duration.0, first.velocity),
        (0, 960, 90)
    );
    let second = imported.tracks[1].part.as_ref().unwrap();
    assert_eq!(second.instrument_id, "strings.violin");
    assert_eq!(second.notes[0].duration.0, 1920);
    assert!(
        (imported.tempo[0].bpm - 120.0).abs() < 1e-9,
        "sin tempo → 120"
    );
}

#[test]
fn rejects_garbage_and_writes_wav() {
    assert!(matches!(
        import_midi(b"esto no es midi"),
        Err(InteropError::Midi(_))
    ));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mezcla.wav");
    let left: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
    let right = vec![2.0; 4800];
    write_wav(&path, &left, &right, 48_000).unwrap();
    let mut r = hound::WavReader::open(&path).unwrap();
    assert_eq!(r.spec().bits_per_sample, 24);
    assert_eq!(r.duration(), 4800);
    let samples: Vec<i32> = r.samples::<i32>().map(|s| s.unwrap()).collect();
    assert_eq!(samples[1], 8_388_607, "se recorta a fondo de escala");
    assert!(!dir.path().join("mezcla.wav.partial").exists());
}

#[test]
fn musicxml_roundtrip_from_notation_export() {
    let mut p = sample_project();
    // Añadir un instrumento transpositor con una nota que cruza la barra (ligadura).
    let mut clar = instruments::instrument("woodwinds.clarinet_bb")
        .unwrap()
        .new_part();
    clar.insert_note(note(960, 1920, Step::D, 0, 5));
    p.tracks
        .push(Track::new_instrument("Clarinete en Si♭", clar));
    // Flauta con corcheas de tresillo y negras de tresillo (2/4).
    let mut flute = instruments::instrument("woodwinds.flute")
        .unwrap()
        .new_part();
    for (i, st) in [Step::C, Step::D, Step::E].into_iter().enumerate() {
        flute.insert_note(note(i as u64 * 320, 320, st, 0, 5));
    }
    for (i, st) in [Step::F, Step::G, Step::A].into_iter().enumerate() {
        flute.insert_note(note(1920 + i as u64 * 640, 640, st, 0, 5));
    }
    p.tracks.push(Track::new_instrument("Flauta", flute));
    let xml = accordo_notation::musicxml::export_project(&p).unwrap();
    assert!(
        xml.contains("<transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose>")
    );
    assert!(xml.contains(r#"<slur type="start" number="1"/>"#));
    assert!(xml.contains("<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>"));
    assert_eq!(
        xml.matches(r#"<tuplet type="start" bracket="yes"/>"#)
            .count(),
        2
    );
    assert!(xml.contains(r#"<syllabic>begin</syllabic><text>Huay</text>"#));
    assert!(xml.contains(r#"<syllabic>end</syllabic><text>no</text>"#));
    assert!(
        xml.contains(r#"<lyric number="2"><syllabic>begin</syllabic><text>Can</text></lyric>"#)
    );
    let imported = musicxml::import_musicxml(xml.as_bytes()).unwrap();

    assert!((imported.tempo[0].bpm - 96.0).abs() < 0.01);
    assert_eq!(imported.tempo[1].at, Tick(7680));
    assert_eq!(
        imported.meter[0].signature,
        TimeSignature::new(2, 4).unwrap()
    );
    assert_eq!(
        imported.meter[1],
        MeterChange {
            bar: 4,
            signature: TimeSignature::new(6, 8).unwrap()
        }
    );
    assert_eq!(
        imported.keys[0].key,
        KeySignature::new(-3, Mode::Minor).unwrap()
    );

    let instrument_tracks: Vec<&Track> = p.tracks.iter().filter(|t| t.part.is_some()).collect();
    assert_eq!(imported.tracks.len(), instrument_tracks.len());
    for (orig, got) in instrument_tracks.iter().zip(&imported.tracks) {
        let (a, b) = (orig.part.as_ref().unwrap(), got.part.as_ref().unwrap());
        assert_eq!(b.instrument_id, a.instrument_id, "{}", orig.name);
        assert_eq!(b.transposition, a.transposition);
        // La ligadura de expresión se compara por el inicio de la nota final.
        let key = |notes: &[NoteEvent], n: &NoteEvent| {
            let slur_end = n
                .slur_to
                .and_then(|to| notes.iter().find(|m| m.id == to))
                .map(|m| m.start.0);
            (
                n.start.0,
                n.duration.0,
                n.pitch.to_string(),
                format!(
                    "{:?}{:?}{:?}{:?}{slur_end:?}",
                    n.articulations, n.dynamic, n.lyric, n.more_verses
                ),
            )
        };
        let mut want: Vec<_> = a.notes.iter().map(|n| key(&a.notes, n)).collect();
        let mut have: Vec<_> = b.notes.iter().map(|n| key(&b.notes, n)).collect();
        want.sort();
        have.sort();
        assert_eq!(have, want, "{}", orig.name);
    }
}

#[test]
fn musicxml_from_another_editor() {
    // Divisiones 2, dos voces con <backup>, acorde y ligadura entre compases.
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Violin</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>2</divisions><key><fifths>2</fifths></key><time><beats>3</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes>
      <direction><direction-type><words>Allegro</words></direction-type><sound tempo="132"/></direction>
      <note><pitch><step>D</step><octave>5</octave></pitch><duration>2</duration><voice>1</voice><type>quarter</type></note>
      <note><chord/><pitch><step>F</step><alter>1</alter><octave>5</octave></pitch><duration>2</duration><voice>1</voice><type>quarter</type></note>
      <note><pitch><step>A</step><octave>5</octave></pitch><duration>4</duration><tie type="start"/><voice>1</voice><type>half</type></note>
      <backup><duration>6</duration></backup>
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>6</duration><voice>2</voice><type>half</type><dot/></note>
    </measure>
    <measure number="2">
      <note><pitch><step>A</step><octave>5</octave></pitch><duration>2</duration><tie type="stop"/><voice>1</voice><type>quarter</type></note>
      <note><grace/><pitch><step>B</step><octave>5</octave></pitch><voice>1</voice><type>eighth</type></note>
      <note><rest/><duration>4</duration><voice>1</voice><type>half</type></note>
    </measure>
  </part>
</score-partwise>"#;
    let r = musicxml::import_musicxml(xml.as_bytes()).unwrap();
    assert!((r.tempo[0].bpm - 132.0).abs() < 1e-9);
    assert_eq!(r.keys[0].key.fifths, 2);
    assert_eq!(r.meter[0].signature, TimeSignature::new(3, 4).unwrap());
    let part = r.tracks[0].part.as_ref().unwrap();
    assert_eq!(part.instrument_id, "strings.violin");
    let mut got: Vec<(u64, u64, String, u8)> = part
        .notes
        .iter()
        .map(|n| (n.start.0, n.duration.0, n.pitch.to_string(), n.voice))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (0, 960, "D5".into(), 1),
            (0, 960, "F#5".into(), 1),
            (0, 2880, "D4".into(), 2),
            // La blanca ligada a la negra del compás 2: una sola nota de 3 negras.
            (960, 2880, "A5".into(), 1),
        ]
    );
}

#[test]
fn musicxml_rejects_invalid_input() {
    assert!(musicxml::import_musicxml(b"<html></html>").is_err());
    assert!(musicxml::import_musicxml(b"\xff\xfe").is_err());
    assert!(matches!(
        musicxml::import_musicxml(br#"<score-timewise version="4.0"></score-timewise>"#),
        Err(InteropError::Unsupported(_))
    ));
    assert!(musicxml::import_musicxml(b"PK\x03\x04garbage").is_err());
}
