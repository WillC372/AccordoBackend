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
