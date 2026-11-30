use super::*;
use accordo_domain::*;

fn rich_project() -> Project {
    let mut p = Project::new("Sinfonía Aurora", 1_700_000_000_000).unwrap();
    p.description = "Proyecto de prueba con todo tipo de datos".into();
    p.contributors.push(Contributor {
        id: Uuid::new_v4(),
        name: "Autor original".into(),
        role: Role::Composer,
        declared_by_user: true,
        locked: false,
    });
    p.contributors.push(Contributor {
        id: Uuid::new_v4(),
        name: "Usuario".into(),
        role: Role::Arranger,
        declared_by_user: true,
        locked: false,
    });
    p.rights.push(RightsRecord {
        id: Uuid::new_v4(),
        subject: RightsSubject::Project,
        layer: RightsLayer::Composition,
        status: RightsStatus::OpenLicense {
            spdx: "CC-BY-4.0".into(),
        },
        attribution: Some("Autor original".into()),
        source: Some("https://example.org/obra".into()),
        notes: None,
        locked: false,
    });
    p.tempo.set(Tick::quarters(16), 96.5).unwrap();
    p.meter.set(4, TimeSignature::new(6, 8).unwrap());
    p.keys.set(KeyChange {
        at: Tick::quarters(32),
        key: KeySignature::new(-3, Mode::Minor).unwrap(),
        confidence: Some(0.62),
    });

    let mut part = Part::new(
        "andean.charango",
        vec![
            Staff {
                clef: Clef::TREBLE,
                lines: 5,
            },
            Staff {
                clef: Clef::TAB,
                lines: 5,
            },
        ],
    );
    part.transposition = Interval::OCTAVE.inverse();
    for (i, (step, alter)) in [(Step::E, 0), (Step::G, 1), (Step::B, -1)]
        .into_iter()
        .enumerate()
    {
        let mut n = NoteEvent::new(
            Tick(i as u64 * 480),
            Tick(480),
            SpelledPitch::new(step, alter, 5).unwrap(),
        )
        .unwrap();
        n.status = NoteStatus::Automatic;
        n.confidence = Some(0.25 * (i + 1) as f32);
        n.tie_to_next = i == 1;
        if i == 0 {
            n.articulations = vec![Articulation::Staccato, Articulation::Accent];
            n.dynamic = Some(Dynamic::Mf);
            n.lyric = Some("Ca".into());
            n.more_verses = vec![String::new(), "Tres".into()];
        }
        part.insert_note(n);
    }
    // Ligadura de expresión de la primera a la última nota.
    let last = part.notes.last().unwrap().id;
    part.notes[0].slur_to = Some(last);
    let mut charango = Track::new_instrument("Charango", part);
    charango.volume_db = -3.5;
    charango.pan = 0.25;
    charango.color = 3;

    let asset_id = Uuid::new_v4();
    let mut audio = Track::new_audio("Mezcla original");
    audio.clips.push(Clip {
        id: Uuid::new_v4(),
        asset_id,
        start_frame: 48_000,
        source_offset_frame: 0,
        length_frames: 96_000,
        gain_db: -1.0,
    });
    let mut vocals = Track::new_audio("Voz (separada)");
    vocals.derived_from = Some(audio.id);
    vocals.mute = true;
    p.assets.push(AssetRef {
        id: asset_id,
        sha256: "00".repeat(32),
        original_name: "cancion.wav".into(),
        relative_path: format!("media/{}.wav", "00".repeat(32)),
        byte_len: 4,
        format: "wav".into(),
        sample_rate: Some(48_000),
        channels: Some(2),
        frames: Some(96_000),
    });
    p.tracks = vec![audio, vocals, charango];
    p
}

#[test]
fn roundtrip_preserves_everything() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Aurora.accordo");
    let project = rich_project();
    let pkg = ProjectPackage::create(&path, &project).unwrap();
    assert_eq!(pkg.load().unwrap(), project);
    drop(pkg);
    let reopened = ProjectPackage::open(&path).unwrap();
    assert_eq!(reopened.load().unwrap(), project);
}

#[test]
fn save_updates_and_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.accordo");
    let mut project = rich_project();
    let mut pkg = ProjectPackage::create(&path, &project).unwrap();
    let track = project.tracks[2].id;
    let mut history = History::new();
    history
        .execute(
            &mut project,
            Command::TransposePart {
                track,
                interval: Interval::MAJOR_SECOND,
            },
        )
        .unwrap();
    let removed = project.tracks[1].id;
    history
        .execute(&mut project, Command::RemoveTrack { id: removed })
        .unwrap();
    pkg.save(&mut project).unwrap();
    drop(pkg);
    let loaded = ProjectPackage::open(&path).unwrap().load().unwrap();
    assert_eq!(loaded, project);
    assert_eq!(loaded.tracks.len(), 2);
}

#[test]
fn uncommitted_write_leaves_previous_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.accordo");
    let original = rich_project();
    let mut pkg = ProjectPackage::create(&path, &original).unwrap();
    let mut changed = original.clone();
    changed.title = "Cambio que nunca se confirma".into();
    changed.tracks.clear();
    {
        let tx = pkg.conn.transaction().unwrap();
        codec::write_project(&tx, &changed).unwrap();
        // Simula un cierre inesperado: la transacción se descarta sin commit.
    }
    assert_eq!(pkg.load().unwrap(), original);
}

#[test]
fn refuses_to_overwrite_or_open_non_packages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.accordo");
    ProjectPackage::create(&path, &rich_project()).unwrap();
    assert!(matches!(
        ProjectPackage::create(&path, &rich_project()),
        Err(StoreError::AlreadyExists(_))
    ));
    assert!(matches!(
        ProjectPackage::open(dir.path()),
        Err(StoreError::NotAPackage(_))
    ));
    // No quedan carpetas temporales tras crear.
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".accordo-new"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn rejects_newer_format() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.accordo");
    let pkg = ProjectPackage::create(&path, &rich_project()).unwrap();
    pkg.conn
        .execute(
            "UPDATE meta SET value = '999' WHERE key = 'format_version'",
            [],
        )
        .unwrap();
    assert!(matches!(
        pkg.load(),
        Err(StoreError::NewerFormat { found: 999, .. })
    ));
    pkg.conn.pragma_update(None, "user_version", 999).unwrap();
    drop(pkg);
    assert!(matches!(
        ProjectPackage::open(&path),
        Err(StoreError::NewerSchema { found: 999, .. })
    ));
}

#[test]
fn media_import_dedupes_and_detects_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.accordo");
    let mut project = Project::new("Medios", 0).unwrap();
    let pkg = ProjectPackage::create(&path, &project).unwrap();
    let src = dir.path().join("Toma 1.WAV");
    fs::write(&src, b"RIFF-fake-audio").unwrap();
    let a = pkg.import_media(&src).unwrap();
    let b = pkg.import_media(&src).unwrap();
    assert_eq!(a.sha256, b.sha256);
    assert_eq!(a.relative_path, b.relative_path);
    assert!(a.relative_path.ends_with(".wav"));
    assert_eq!(fs::read_dir(path.join("media")).unwrap().count(), 1);
    project.assets.push(a.clone());
    assert!(pkg.missing_media(&project).is_empty());
    assert!(pkg.corrupted_media(&project).unwrap().is_empty());
    fs::write(path.join(&a.relative_path), b"RIFF-fake-audiX").unwrap();
    assert_eq!(pkg.corrupted_media(&project).unwrap(), vec![a.id]);
    fs::remove_file(path.join(&a.relative_path)).unwrap();
    assert_eq!(pkg.missing_media(&project), vec![a.id]);
}

#[test]
fn versions_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.accordo");
    let mut project = rich_project();
    let pkg = ProjectPackage::create(&path, &project).unwrap();
    let v1 = pkg
        .create_version(&project, "Antes del arreglo", "user", None)
        .unwrap();
    let snapshot = project.clone();
    project.title = "Arreglo para conjunto andino".into();
    let v2 = pkg
        .create_version(&project, "Propuesta IA 1", "amt-v1", Some(v1.id))
        .unwrap();
    let list = pkg.list_versions().unwrap();
    assert_eq!(list, vec![v1.clone(), v2.clone()]);
    assert_eq!(pkg.load_version(v1.id).unwrap(), snapshot);
    assert_eq!(
        pkg.load_version(v2.id).unwrap().title,
        "Arreglo para conjunto andino"
    );
    assert!(matches!(
        pkg.load_version(Uuid::new_v4()),
        Err(StoreError::VersionNotFound(_))
    ));
}

#[test]
fn recovery_flow() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.accordo");
    let mut project = rich_project();
    let pkg = ProjectPackage::create(&path, &project).unwrap();
    assert!(pkg.read_recovery().unwrap().is_none());
    project.title = "Trabajo sin guardar".into();
    pkg.write_recovery(&project).unwrap();
    drop(pkg);
    // "Cierre inesperado": al reabrir se ofrece la recuperación.
    let mut pkg = ProjectPackage::open(&path).unwrap();
    let rec = pkg
        .read_recovery()
        .unwrap()
        .expect("debe existir recuperación");
    assert_eq!(rec.project.title, "Trabajo sin guardar");
    // Al guardar se elimina el autoguardado.
    let mut recovered = rec.project;
    pkg.save(&mut recovered).unwrap();
    assert!(pkg.read_recovery().unwrap().is_none());
}

#[test]
fn backups_rotate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.accordo");
    let mut project = rich_project();
    let mut pkg = ProjectPackage::create(&path, &project).unwrap();
    for i in 0..(BACKUPS_KEPT + 3) {
        project.description = format!("guardado {i}");
        pkg.save(&mut project).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let backups = pkg.backups().unwrap();
    assert_eq!(backups.len(), BACKUPS_KEPT);
    // Cada copia es un proyecto válido.
    let conn = Connection::open(backups.last().unwrap()).unwrap();
    let restored = codec::read_project(&conn).unwrap();
    assert_eq!(
        restored.description,
        format!("guardado {}", BACKUPS_KEPT + 1)
    );
}

#[test]
fn save_as_copies_media() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.accordo");
    let mut project = Project::new("Original", 0).unwrap();
    let pkg = ProjectPackage::create(&path, &project).unwrap();
    let src = dir.path().join("x.flac");
    fs::write(&src, b"fLaC-data").unwrap();
    project.assets.push(pkg.import_media(&src).unwrap());
    let copy = pkg.save_as(&project, dir.path().join("b.accordo")).unwrap();
    let loaded = copy.load().unwrap();
    assert_ne!(loaded.id, project.id);
    assert_eq!(loaded.assets, project.assets);
    assert!(copy.missing_media(&loaded).is_empty());
}

#[test]
fn migrates_v1_projects() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("viejo.accordo");
    let mut project = rich_project();
    for t in &mut project.tracks {
        if let Some(p) = &mut t.part {
            for n in &mut p.notes {
                n.articulations.clear();
                n.dynamic = None;
                n.lyric = None;
                n.slur_to = None;
                n.more_verses.clear();
            }
        }
    }
    let pkg = ProjectPackage::create(&path, &project).unwrap();
    // Simular un archivo de la versión 1 del esquema.
    pkg.conn
        .execute_batch(
            "ALTER TABLE note_event DROP COLUMN articulations;
             ALTER TABLE note_event DROP COLUMN dynamic;
             ALTER TABLE note_event DROP COLUMN lyric;
             ALTER TABLE note_event DROP COLUMN slur_to;
             ALTER TABLE note_event DROP COLUMN more_verses;
             ALTER TABLE contributor DROP COLUMN locked;
             ALTER TABLE rights_record DROP COLUMN locked;
             PRAGMA user_version = 1;",
        )
        .unwrap();
    drop(pkg);
    let reopened = ProjectPackage::open(&path).unwrap();
    let version: u32 = reopened
        .conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, schema::SCHEMA_VERSION);
    assert_eq!(reopened.load().unwrap(), project);
}
