//! Conversión entre el modelo de dominio y las tablas de `project.db`.

use accordo_domain::{
    AssetRef, Clip, Contributor, Interval, KeyChange, KeyMap, KeySignature, MeterChange, MeterMap,
    NoteEvent, Part, Project, RightsRecord, SpelledPitch, TempoChange, TempoMap, Tick,
    TimeSignature, Track,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::StoreError;

/// Serializa una variante de enum simple como texto ("Composer", "manual"…).
fn enum_str<T: Serialize>(v: &T) -> Result<String, StoreError> {
    let json = serde_json::to_string(v)?;
    Ok(json.trim_matches('"').to_owned())
}

fn parse_enum<T: DeserializeOwned>(s: &str) -> Result<T, StoreError> {
    Ok(serde_json::from_value(serde_json::Value::String(
        s.to_owned(),
    ))?)
}

fn uuid(s: &str) -> Result<Uuid, StoreError> {
    Uuid::parse_str(s).map_err(|e| StoreError::Corrupt(format!("invalid uuid {s}: {e}")))
}

const CONTENT_TABLES: &[&str] = &[
    "note_event",
    "clip",
    "part",
    "track",
    "tempo_change",
    "meter_change",
    "key_change",
    "contributor",
    "asset",
    "rights_record",
    "project",
];

/// Escribe el proyecto completo dentro de la transacción recibida.
/// Si la transacción no se confirma, el archivo conserva el estado anterior.
pub fn write_project(tx: &Transaction<'_>, p: &Project) -> Result<(), StoreError> {
    for table in CONTENT_TABLES {
        tx.execute(&format!("DELETE FROM {table}"), [])?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES ('format_version', ?1)",
        [p.format_version.to_string()],
    )?;
    tx.execute(
        "INSERT INTO project(id, title, description, created_ms, modified_ms, sample_rate)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            p.id.to_string(),
            p.title,
            p.description,
            p.created_ms,
            p.modified_ms,
            p.sample_rate
        ],
    )?;

    let mut stmt = tx.prepare(
        "INSERT INTO contributor(id, ord, name, role, declared_by_user, locked)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (i, c) in p.contributors.iter().enumerate() {
        stmt.execute(params![
            c.id.to_string(),
            i as i64,
            c.name,
            enum_str(&c.role)?,
            c.declared_by_user,
            c.locked
        ])?;
    }

    let mut stmt = tx.prepare(
        "INSERT INTO asset(id, ord, sha256, original_name, relative_path, byte_len, format,
                           sample_rate, channels, frames)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for (i, a) in p.assets.iter().enumerate() {
        stmt.execute(params![
            a.id.to_string(),
            i as i64,
            a.sha256,
            a.original_name,
            a.relative_path,
            a.byte_len as i64,
            a.format,
            a.sample_rate,
            a.channels,
            a.frames.map(|f| f as i64)
        ])?;
    }

    let mut stmt = tx.prepare(
        "INSERT INTO rights_record(id, ord, subject, layer, status, attribution, source, notes, locked)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;
    for (i, r) in p.rights.iter().enumerate() {
        stmt.execute(params![
            r.id.to_string(),
            i as i64,
            serde_json::to_string(&r.subject)?,
            enum_str(&r.layer)?,
            serde_json::to_string(&r.status)?,
            r.attribution,
            r.source,
            r.notes,
            r.locked
        ])?;
    }

    let mut stmt = tx.prepare("INSERT INTO tempo_change(at_tick, bpm) VALUES (?1, ?2)")?;
    for c in p.tempo.changes() {
        stmt.execute(params![c.at.0 as i64, c.bpm])?;
    }
    let mut stmt =
        tx.prepare("INSERT INTO meter_change(bar, numerator, denominator) VALUES (?1, ?2, ?3)")?;
    for c in p.meter.changes() {
        stmt.execute(params![
            c.bar,
            c.signature.numerator,
            c.signature.denominator
        ])?;
    }
    let mut stmt = tx.prepare(
        "INSERT INTO key_change(at_tick, fifths, mode, confidence) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for c in p.keys.changes() {
        stmt.execute(params![
            c.at.0 as i64,
            c.key.fifths,
            enum_str(&c.key.mode)?,
            c.confidence.map(f64::from)
        ])?;
    }

    let mut track_stmt = tx.prepare(
        "INSERT INTO track(id, ord, name, kind, color, volume_db, pan, mute, solo, derived_from)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    let mut part_stmt = tx.prepare(
        "INSERT INTO part(track_id, instrument_id, transposition_steps, transposition_semitones, staves)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let mut note_stmt = tx.prepare(
        "INSERT INTO note_event(id, track_id, start_tick, duration_tick, step, alter_semis, octave,
                                velocity, voice, staff, tie_to_next, status, confidence,
                                articulations, dynamic, lyric, slur_to, more_verses)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
    )?;
    let mut clip_stmt = tx.prepare(
        "INSERT INTO clip(id, track_id, ord, asset_id, start_frame, source_offset_frame,
                          length_frames, gain_db)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for (i, t) in p.tracks.iter().enumerate() {
        let tid = t.id.to_string();
        track_stmt.execute(params![
            tid,
            i as i64,
            t.name,
            enum_str(&t.kind)?,
            t.color,
            f64::from(t.volume_db),
            f64::from(t.pan),
            t.mute,
            t.solo,
            t.derived_from.map(|d| d.to_string())
        ])?;
        if let Some(part) = &t.part {
            part_stmt.execute(params![
                tid,
                part.instrument_id,
                part.transposition.steps,
                part.transposition.semitones,
                serde_json::to_string(&part.staves)?
            ])?;
            for n in &part.notes {
                note_stmt.execute(params![
                    n.id.to_string(),
                    tid,
                    n.start.0 as i64,
                    n.duration.0 as i64,
                    enum_str(&n.pitch.step)?,
                    n.pitch.alter,
                    n.pitch.octave,
                    n.velocity,
                    n.voice,
                    n.staff,
                    n.tie_to_next,
                    enum_str(&n.status)?,
                    n.confidence.map(f64::from),
                    serde_json::to_string(&n.articulations)?,
                    n.dynamic.map(|d| enum_str(&d)).transpose()?,
                    n.lyric,
                    n.slur_to.map(|s| s.to_string()),
                    serde_json::to_string(&n.more_verses)?
                ])?;
            }
        }
        for (ci, c) in t.clips.iter().enumerate() {
            clip_stmt.execute(params![
                c.id.to_string(),
                tid,
                ci as i64,
                c.asset_id.to_string(),
                c.start_frame as i64,
                c.source_offset_frame as i64,
                c.length_frames as i64,
                f64::from(c.gain_db)
            ])?;
        }
    }
    Ok(())
}

/// Lee el proyecto completo y valida su coherencia.
pub fn read_project(conn: &Connection) -> Result<Project, StoreError> {
    let format_version: u32 = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'format_version'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .ok_or_else(|| StoreError::Corrupt("missing format_version".into()))?
        .parse()
        .map_err(|_| StoreError::Corrupt("invalid format_version".into()))?;
    if format_version > accordo_domain::FORMAT_VERSION {
        return Err(StoreError::NewerFormat {
            found: format_version,
            supported: accordo_domain::FORMAT_VERSION,
        });
    }

    let (id, title, description, created_ms, modified_ms, sample_rate) = conn
        .query_row(
            "SELECT id, title, description, created_ms, modified_ms, sample_rate FROM project",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, u32>(5)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| StoreError::Corrupt("missing project row".into()))?;

    let mut contributors = Vec::new();
    let mut stmt = conn
        .prepare("SELECT id, name, role, declared_by_user, locked FROM contributor ORDER BY ord")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        contributors.push(Contributor {
            id: uuid(&r.get::<_, String>(0)?)?,
            name: r.get(1)?,
            role: parse_enum(&r.get::<_, String>(2)?)?,
            declared_by_user: r.get(3)?,
            locked: r.get(4)?,
        });
    }

    let mut assets = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT id, sha256, original_name, relative_path, byte_len, format, sample_rate, channels,
                frames FROM asset ORDER BY ord",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        assets.push(AssetRef {
            id: uuid(&r.get::<_, String>(0)?)?,
            sha256: r.get(1)?,
            original_name: r.get(2)?,
            relative_path: r.get(3)?,
            byte_len: r.get::<_, i64>(4)? as u64,
            format: r.get(5)?,
            sample_rate: r.get(6)?,
            channels: r.get(7)?,
            frames: r.get::<_, Option<i64>>(8)?.map(|f| f as u64),
        });
    }

    let mut rights = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT id, subject, layer, status, attribution, source, notes, locked FROM rights_record ORDER BY ord",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        rights.push(RightsRecord {
            id: uuid(&r.get::<_, String>(0)?)?,
            subject: serde_json::from_str(&r.get::<_, String>(1)?)?,
            layer: parse_enum(&r.get::<_, String>(2)?)?,
            status: serde_json::from_str(&r.get::<_, String>(3)?)?,
            attribution: r.get(4)?,
            source: r.get(5)?,
            notes: r.get(6)?,
            locked: r.get(7)?,
        });
    }

    let mut tempo = Vec::new();
    let mut stmt = conn.prepare("SELECT at_tick, bpm FROM tempo_change ORDER BY at_tick")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        tempo.push(TempoChange {
            at: Tick(r.get::<_, i64>(0)? as u64),
            bpm: r.get(1)?,
        });
    }

    let mut meter = Vec::new();
    let mut stmt =
        conn.prepare("SELECT bar, numerator, denominator FROM meter_change ORDER BY bar")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        meter.push(MeterChange {
            bar: r.get(0)?,
            signature: TimeSignature::new(r.get(1)?, r.get(2)?)?,
        });
    }

    let mut keys = Vec::new();
    let mut stmt =
        conn.prepare("SELECT at_tick, fifths, mode, confidence FROM key_change ORDER BY at_tick")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        keys.push(KeyChange {
            at: Tick(r.get::<_, i64>(0)? as u64),
            key: KeySignature::new(r.get(1)?, parse_enum(&r.get::<_, String>(2)?)?)?,
            confidence: r.get::<_, Option<f64>>(3)?.map(|c| c as f32),
        });
    }

    let mut tracks = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT id, name, kind, color, volume_db, pan, mute, solo, derived_from
         FROM track ORDER BY ord",
    )?;
    let mut part_stmt = conn.prepare(
        "SELECT instrument_id, transposition_steps, transposition_semitones, staves
         FROM part WHERE track_id = ?1",
    )?;
    let mut note_stmt = conn.prepare(
        "SELECT id, start_tick, duration_tick, step, alter_semis, octave, velocity, voice, staff,
                tie_to_next, status, confidence, articulations, dynamic, lyric, slur_to,
                more_verses
         FROM note_event WHERE track_id = ?1 ORDER BY start_tick, id",
    )?;
    let mut clip_stmt = conn.prepare(
        "SELECT id, asset_id, start_frame, source_offset_frame, length_frames, gain_db
         FROM clip WHERE track_id = ?1 ORDER BY ord",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let tid: String = r.get(0)?;
        let part = part_stmt
            .query_row([&tid], |pr| {
                Ok((
                    pr.get::<_, String>(0)?,
                    pr.get::<_, i8>(1)?,
                    pr.get::<_, i8>(2)?,
                    pr.get::<_, String>(3)?,
                ))
            })
            .optional()?;
        let part = match part {
            Some((instrument_id, steps, semis, staves)) => {
                let mut notes = Vec::new();
                let mut nrows = note_stmt.query([&tid])?;
                while let Some(n) = nrows.next()? {
                    let note = NoteEvent {
                        id: uuid(&n.get::<_, String>(0)?)?,
                        start: Tick(n.get::<_, i64>(1)? as u64),
                        duration: Tick(n.get::<_, i64>(2)? as u64),
                        pitch: SpelledPitch::new(
                            parse_enum(&n.get::<_, String>(3)?)?,
                            n.get(4)?,
                            n.get(5)?,
                        )?,
                        velocity: n.get(6)?,
                        voice: n.get(7)?,
                        staff: n.get(8)?,
                        tie_to_next: n.get(9)?,
                        status: parse_enum(&n.get::<_, String>(10)?)?,
                        confidence: n.get::<_, Option<f64>>(11)?.map(|c| c as f32),
                        articulations: serde_json::from_str(&n.get::<_, String>(12)?)?,
                        dynamic: n
                            .get::<_, Option<String>>(13)?
                            .map(|d| parse_enum(&d))
                            .transpose()?,
                        lyric: n.get(14)?,
                        slur_to: n
                            .get::<_, Option<String>>(15)?
                            .map(|s| uuid(&s))
                            .transpose()?,
                        more_verses: serde_json::from_str(&n.get::<_, String>(16)?)?,
                    };
                    note.validate()?;
                    notes.push(note);
                }
                Some(Part {
                    instrument_id,
                    transposition: Interval::new(steps, semis),
                    staves: serde_json::from_str(&staves)?,
                    notes,
                })
            }
            None => None,
        };
        let mut clips = Vec::new();
        let mut crows = clip_stmt.query([&tid])?;
        while let Some(c) = crows.next()? {
            clips.push(Clip {
                id: uuid(&c.get::<_, String>(0)?)?,
                asset_id: uuid(&c.get::<_, String>(1)?)?,
                start_frame: c.get::<_, i64>(2)? as u64,
                source_offset_frame: c.get::<_, i64>(3)? as u64,
                length_frames: c.get::<_, i64>(4)? as u64,
                gain_db: c.get::<_, f64>(5)? as f32,
            });
        }
        tracks.push(Track {
            id: uuid(&tid)?,
            name: r.get(1)?,
            kind: parse_enum(&r.get::<_, String>(2)?)?,
            color: r.get(3)?,
            volume_db: r.get::<_, f64>(4)? as f32,
            pan: r.get::<_, f64>(5)? as f32,
            mute: r.get(6)?,
            solo: r.get(7)?,
            part,
            clips,
            derived_from: r
                .get::<_, Option<String>>(8)?
                .map(|d| uuid(&d))
                .transpose()?,
        });
    }

    Ok(Project {
        id: uuid(&id)?,
        format_version,
        title,
        description,
        created_ms,
        modified_ms,
        sample_rate,
        contributors,
        tempo: TempoMap::from_changes(tempo)?,
        meter: MeterMap::from_changes(meter)?,
        keys: KeyMap::from_changes(keys)?,
        tracks,
        assets,
        rights,
    })
}
