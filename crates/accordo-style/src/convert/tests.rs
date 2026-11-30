use super::*;
use accordo_domain::{KeySignature, Mode, Step, instruments};

fn ts(n: u8, d: u8) -> TimeSignature {
    TimeSignature::new(n, d).unwrap()
}

fn melody(notes: &[(u64, u64, Step, i8)]) -> Part {
    let mut p = instruments::instrument("strings.violin")
        .unwrap()
        .new_part();
    for &(s, d, step, oct) in notes {
        p.insert_note(
            NoteEvent::new(Tick(s), Tick(d), SpelledPitch::new(step, 0, oct).unwrap()).unwrap(),
        );
    }
    p
}

/// Plantilla de prueba (no es un ritmo real): bajo en la raíz al inicio del
/// compás, quinta en el segundo pulso; acorde en cada pulso; bombo en el 1.
fn pattern(name: &str, meter: TimeSignature) -> RhythmPattern {
    let mut p = RhythmPattern::new(name, "prueba", meter, 1);
    let beat = beat_ticks(meter) as u32;
    p.bass = vec![
        crate::BassHit {
            at: 0,
            dur: beat,
            degree: BassDegree::Root,
            velocity: 90,
        },
        crate::BassHit {
            at: beat,
            dur: beat,
            degree: BassDegree::Fifth,
            velocity: 80,
        },
    ];
    p.harmony = (0..beats(meter) as u32)
        .map(|i| crate::ChordHit {
            at: i * beat,
            dur: beat / 2,
            velocity: 70,
        })
        .collect();
    p.percussion = vec![crate::DrumHit {
        at: 0,
        dur: 120,
        key: 36,
        velocity: 100,
    }];
    p
}

fn project(meter: TimeSignature, bpm: f64) -> Project {
    let mut p = Project::new("Ritmo", 0).unwrap();
    p.meter.set(0, meter);
    p.tempo.set(Tick(0), bpm).unwrap();
    p.keys.set(KeyChange {
        at: Tick(0),
        key: KeySignature::new(0, Mode::Major).unwrap(),
        confidence: None,
    });
    p
}

#[test]
fn six_eight_to_two_four_keeps_the_pulse() {
    // 6/8 a 120 negras/min: dos compases en Do (Do-Mi-Sol, Sol-Si-Re).
    let p = project(ts(6, 8), 120.0);
    let m = melody(&[
        (0, 480, Step::C, 5),
        (480, 480, Step::E, 5),
        (960, 480, Step::G, 5),
        (1440, 1440, Step::C, 5),
        (2880, 480, Step::G, 4),
        (3360, 480, Step::B, 4),
        (3840, 480, Step::D, 5),
        (4320, 1440, Step::G, 4),
    ]);
    let target = pattern("dos-cuartos", ts(2, 4));
    let sections = [Section {
        start_bar: 0,
        end_bar: 2,
        bass: Some(target.id),
        harmony: Some(target.id),
        percussion: Some(target.id),
    }];
    let c = convert(
        &p,
        &m,
        &sections,
        std::slice::from_ref(&target),
        &ConvertOptions::default(),
    )
    .unwrap();
    assert_eq!(c.meter, vec![(0, ts(2, 4)), (2, ts(6, 8))]);
    // Corcheas de 6/8 → tresillos de 2/4 (proporción exacta).
    let starts: Vec<u64> = c.melody.iter().map(|n| n.start.0).collect();
    assert_eq!(starts, [0, 320, 640, 960, 1920, 2240, 2560, 2880]);
    assert_eq!(c.melody[3].duration.0, 960);
    // El pulso dura lo mismo: 120 × 960/1440 = 80 negras/min, y vuelve después.
    assert_eq!(c.tempo[0], (Tick(0), 80.0));
    assert_eq!(c.tempo.last().unwrap(), &(Tick(3840), 120.0));
    // Bajo: raíz y quinta de cada acorde (I y V).
    let bass: Vec<(u64, u8)> = c
        .bass
        .iter()
        .map(|n| (n.start.0, n.pitch.midi() % 12))
        .collect();
    assert_eq!(bass, [(0, 0), (960, 7), (1920, 7), (2880, 2)]);
    // Acordes en cada pulso (3 notas) y bombo al inicio de cada compás.
    assert_eq!(c.harmony.len(), 2 * 2 * 3);
    assert_eq!(
        c.percussion.iter().map(|n| n.start.0).collect::<Vec<_>>(),
        [0, 1920]
    );
    assert!(c.percussion.iter().all(|n| n.pitch.midi() == 36));
}

#[test]
fn sixteenth_grid_and_unchanged_bars() {
    let p = project(ts(6, 8), 120.0);
    let m = melody(&[
        (0, 480, Step::C, 5),
        (480, 480, Step::D, 5),
        (960, 480, Step::E, 5),
    ]);
    let target = pattern("dos-cuartos", ts(2, 4));
    let sections = [Section {
        start_bar: 0,
        end_bar: 1,
        bass: None,
        harmony: Some(target.id),
        percussion: None,
    }];
    let opts = ConvertOptions {
        quantize: Quantize::Sixteenth,
        ..ConvertOptions::default()
    };
    let c = convert(&p, &m, &sections, std::slice::from_ref(&target), &opts).unwrap();
    let starts: Vec<(u64, u64)> = c.melody.iter().map(|n| (n.start.0, n.duration.0)).collect();
    assert_eq!(starts, [(0, 240), (240, 480), (720, 240)]);
    assert!(c.bass.is_empty() && c.percussion.is_empty());
}

#[test]
fn mixing_rhythms_by_section_and_by_layer() {
    // 4 compases de 6/8: el primer par en un ritmo de 6/8, el segundo en 2/4,
    // y en el segundo par el bajo de una plantilla y la percusión de otra.
    let p = project(ts(6, 8), 120.0);
    let m = melody(
        &(0..8)
            .map(|i| (i * 1440, 1440, Step::C, 5))
            .collect::<Vec<_>>(),
    );
    let a = pattern("seis-octavos", ts(6, 8));
    let b = pattern("dos-cuartos", ts(2, 4));
    let mut c2 = pattern("dos-cuartos-percusion", ts(2, 4));
    c2.percussion = vec![crate::DrumHit {
        at: 480,
        dur: 120,
        key: 38,
        velocity: 90,
    }];
    let sections = [
        Section {
            start_bar: 0,
            end_bar: 2,
            bass: Some(a.id),
            harmony: Some(a.id),
            percussion: Some(a.id),
        },
        Section {
            start_bar: 2,
            end_bar: 4,
            bass: Some(b.id),
            harmony: None,
            percussion: Some(c2.id),
        },
    ];
    let all = [a.clone(), b.clone(), c2.clone()];
    let c = convert(&p, &m, &sections, &all, &ConvertOptions::default()).unwrap();
    assert_eq!(c.meter, vec![(0, ts(6, 8)), (2, ts(2, 4)), (4, ts(6, 8))]);
    // Compases 3 y 4 empiezan en 5760 y 7680 (2 × 2880 + 1920).
    let snares: Vec<u64> = c
        .percussion
        .iter()
        .filter(|n| n.pitch.midi() == 38)
        .map(|n| n.start.0)
        .collect();
    assert_eq!(snares, [5760 + 480, 7680 + 480]);
    let kicks: Vec<u64> = c
        .percussion
        .iter()
        .filter(|n| n.pitch.midi() == 36)
        .map(|n| n.start.0)
        .collect();
    assert_eq!(kicks, [0, 2880]);
    // Sin acordes en la segunda sección (capa vacía).
    assert!(c.harmony.iter().all(|n| n.start.0 < 5760));
    // Las capas de una sección deben compartir compás.
    let bad = [Section {
        start_bar: 0,
        end_bar: 2,
        bass: Some(a.id),
        harmony: None,
        percussion: Some(b.id),
    }];
    assert_eq!(
        convert(&p, &m, &bad, &all, &ConvertOptions::default())
            .unwrap_err()
            .code(),
        "style.invalid_section"
    );
    let overlap = [
        sections[0].clone(),
        Section {
            start_bar: 1,
            ..sections[1].clone()
        },
    ];
    assert!(convert(&p, &m, &overlap, &all, &ConvertOptions::default()).is_err());
}

#[test]
fn different_number_of_beats_maps_by_bar() {
    // 3/4 a 2/4: las tres negras se reparten en el compás de 2/4.
    let p = project(ts(3, 4), 90.0);
    let m = melody(&[
        (0, 960, Step::C, 5),
        (960, 960, Step::D, 5),
        (1920, 960, Step::E, 5),
    ]);
    let target = pattern("dos-cuartos", ts(2, 4));
    let s = [Section {
        start_bar: 0,
        end_bar: 1,
        bass: Some(target.id),
        harmony: None,
        percussion: None,
    }];
    let c = convert(
        &p,
        &m,
        &s,
        std::slice::from_ref(&target),
        &ConvertOptions::default(),
    )
    .unwrap();
    let got: Vec<(u64, u64)> = c.melody.iter().map(|n| (n.start.0, n.duration.0)).collect();
    assert_eq!(got, [(0, 640), (640, 640), (1280, 640)]);
}

#[test]
fn pattern_validation_and_json() {
    let mut p = pattern("ok", ts(2, 4));
    assert!(p.validate().is_ok());
    let json = serde_json::to_string(&p).unwrap();
    let back: RhythmPattern = serde_json::from_str(&json).unwrap();
    assert_eq!(back, p);
    p.percussion[0].key = 20;
    assert!(p.validate().is_err());
    let mut q = pattern("fuera", ts(2, 4));
    q.bass[0].at = 1920;
    assert!(q.validate().is_err());
}
