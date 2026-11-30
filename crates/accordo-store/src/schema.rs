//! Esquema SQLite del archivo `project.db` y sus migraciones.
//!
//! Las migraciones solo avanzan. Un archivo con una versión de esquema más
//! nueva que la soportada se rechaza para no perder datos al guardarlo.

use rusqlite::Connection;

use crate::StoreError;

/// Versión de esquema que produce este código.
pub const SCHEMA_VERSION: u32 = 5;

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE project (
        id          TEXT PRIMARY KEY,
        title       TEXT NOT NULL,
        description TEXT NOT NULL,
        created_ms  INTEGER NOT NULL,
        modified_ms INTEGER NOT NULL,
        sample_rate INTEGER NOT NULL
    );
    CREATE TABLE contributor (
        id               TEXT PRIMARY KEY,
        ord              INTEGER NOT NULL,
        name             TEXT NOT NULL,
        role             TEXT NOT NULL,
        declared_by_user INTEGER NOT NULL
    );
    CREATE TABLE asset (
        id            TEXT PRIMARY KEY,
        ord           INTEGER NOT NULL,
        sha256        TEXT NOT NULL,
        original_name TEXT NOT NULL,
        relative_path TEXT NOT NULL,
        byte_len      INTEGER NOT NULL,
        format        TEXT NOT NULL,
        sample_rate   INTEGER,
        channels      INTEGER,
        frames        INTEGER
    );
    CREATE TABLE rights_record (
        id          TEXT PRIMARY KEY,
        ord         INTEGER NOT NULL,
        subject     TEXT NOT NULL,
        layer       TEXT NOT NULL,
        status      TEXT NOT NULL,
        attribution TEXT,
        source      TEXT,
        notes       TEXT
    );
    CREATE TABLE tempo_change (
        at_tick INTEGER PRIMARY KEY,
        bpm     REAL NOT NULL
    );
    CREATE TABLE meter_change (
        bar         INTEGER PRIMARY KEY,
        numerator   INTEGER NOT NULL,
        denominator INTEGER NOT NULL
    );
    CREATE TABLE key_change (
        at_tick    INTEGER PRIMARY KEY,
        fifths     INTEGER NOT NULL,
        mode       TEXT NOT NULL,
        confidence REAL
    );
    CREATE TABLE track (
        id           TEXT PRIMARY KEY,
        ord          INTEGER NOT NULL,
        name         TEXT NOT NULL,
        kind         TEXT NOT NULL,
        color        INTEGER NOT NULL,
        volume_db    REAL NOT NULL,
        pan          REAL NOT NULL,
        mute         INTEGER NOT NULL,
        solo         INTEGER NOT NULL,
        derived_from TEXT
    );
    CREATE TABLE part (
        track_id                TEXT PRIMARY KEY REFERENCES track(id) ON DELETE CASCADE,
        instrument_id           TEXT NOT NULL,
        transposition_steps     INTEGER NOT NULL,
        transposition_semitones INTEGER NOT NULL,
        staves                  TEXT NOT NULL
    );
    CREATE TABLE note_event (
        id            TEXT PRIMARY KEY,
        track_id      TEXT NOT NULL REFERENCES track(id) ON DELETE CASCADE,
        start_tick    INTEGER NOT NULL,
        duration_tick INTEGER NOT NULL,
        step          TEXT NOT NULL,
        alter_semis   INTEGER NOT NULL,
        octave        INTEGER NOT NULL,
        velocity      INTEGER NOT NULL,
        voice         INTEGER NOT NULL,
        staff         INTEGER NOT NULL,
        tie_to_next   INTEGER NOT NULL,
        status        TEXT NOT NULL,
        confidence    REAL
    );
    CREATE INDEX note_event_track_start ON note_event(track_id, start_tick);
    CREATE TABLE clip (
        id                  TEXT PRIMARY KEY,
        track_id            TEXT NOT NULL REFERENCES track(id) ON DELETE CASCADE,
        ord                 INTEGER NOT NULL,
        asset_id            TEXT NOT NULL,
        start_frame         INTEGER NOT NULL,
        source_offset_frame INTEGER NOT NULL,
        length_frames       INTEGER NOT NULL,
        gain_db             REAL NOT NULL
    );
    CREATE TABLE version (
        id         TEXT PRIMARY KEY,
        parent_id  TEXT,
        name       TEXT NOT NULL,
        author     TEXT NOT NULL,
        created_ms INTEGER NOT NULL,
        snapshot   BLOB NOT NULL
    );
    "#,
    // v2: articulaciones, dinámicas y letra por nota.
    r#"
    ALTER TABLE note_event ADD COLUMN articulations TEXT NOT NULL DEFAULT '[]';
    ALTER TABLE note_event ADD COLUMN dynamic TEXT;
    ALTER TABLE note_event ADD COLUMN lyric TEXT;
    "#,
    // v3: ligaduras de expresión.
    r#"
    ALTER TABLE note_event ADD COLUMN slur_to TEXT;
    "#,
    // v4: estrofas adicionales de la letra.
    r#"
    ALTER TABLE note_event ADD COLUMN more_verses TEXT NOT NULL DEFAULT '[]';
    "#,
    // v5: propietarios bloqueados de obras registradas.
    r#"
    ALTER TABLE contributor ADD COLUMN locked INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE rights_record ADD COLUMN locked INTEGER NOT NULL DEFAULT 0;
    "#,
];

pub fn configure(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = FULL;
         PRAGMA foreign_keys = ON;",
    )?;
    Ok(())
}

/// Aplica las migraciones pendientes dentro de una transacción.
pub fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    let current: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if current > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }
    let tx = conn.transaction()?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as u32)?;
    }
    tx.commit()?;
    Ok(())
}
