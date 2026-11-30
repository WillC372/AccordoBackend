//! Comandos del dominio con deshacer/rehacer.
//!
//! Cada comando, al aplicarse, devuelve su inverso exacto. Si falla, el
//! proyecto queda intacto (los comandos compuestos revierten lo aplicado).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::DomainError;
use crate::model::{AssetRef, Clip, NoteEvent, Project, Track};
use crate::pitch::Interval;
use crate::rights::{Contributor, RightsRecord};
use crate::time::{KeyChange, Tick, TimeSignature};

/// Parámetros de mezcla de una pista.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackMix {
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    SetTitle {
        title: String,
    },
    SetDescription {
        description: String,
    },
    AddTrack {
        index: usize,
        track: Box<Track>,
    },
    RemoveTrack {
        id: Uuid,
    },
    RenameTrack {
        id: Uuid,
        name: String,
    },
    SetTrackMix {
        id: Uuid,
        mix: TrackMix,
    },
    InsertNote {
        track: Uuid,
        note: NoteEvent,
    },
    RemoveNote {
        track: Uuid,
        note_id: Uuid,
    },
    ReplaceNote {
        track: Uuid,
        note: NoteEvent,
    },
    TransposePart {
        track: Uuid,
        interval: Interval,
    },
    SetTempo {
        at: Tick,
        bpm: f64,
    },
    RemoveTempo {
        at: Tick,
    },
    SetMeter {
        bar: u32,
        signature: TimeSignature,
    },
    RemoveMeter {
        bar: u32,
    },
    SetKey {
        change: KeyChange,
    },
    RemoveKey {
        at: Tick,
    },
    AddContributor {
        contributor: Contributor,
    },
    RemoveContributor {
        id: Uuid,
    },
    AddRights {
        record: RightsRecord,
    },
    RemoveRights {
        id: Uuid,
    },
    /// Reemplaza un registro de derechos existente (mismo `id`).
    /// Cambia el instrumento de una parte (claves, transposición escrita).
    /// Las alturas que suenan no cambian; para cambiar de octava se combina
    /// con `TransposePart` en un `Batch`.
    SetPartInstrument {
        track: Uuid,
        instrument_id: String,
        transposition: Interval,
        staves: Vec<crate::model::Staff>,
    },
    UpdateRights {
        record: RightsRecord,
    },
    /// Varios comandos como una sola acción de deshacer.
    Batch {
        label: String,
        commands: Vec<Command>,
    },
    /// Reemplaza todo el contenido por una instantánea (restaurar versión).
    /// Conserva el identificador y la fecha de creación del proyecto actual.
    RestoreSnapshot {
        project: Box<Project>,
    },
    AddAsset {
        asset: AssetRef,
    },
    /// Quita clips de una pista y añade otros, como una sola acción.
    /// Cubre mover, dividir, recortar, duplicar y borrar clips.
    ReplaceClips {
        label: String,
        track: Uuid,
        remove: Vec<Uuid>,
        add: Vec<Clip>,
    },
    RemoveAsset {
        id: Uuid,
    },
}

impl Command {
    /// Clave estable para mostrar el comando en el historial (traducible).
    pub fn label_key(&self) -> &str {
        match self {
            Self::SetTitle { .. } => "cmd.set_title",
            Self::SetDescription { .. } => "cmd.set_description",
            Self::AddTrack { .. } => "cmd.add_track",
            Self::RemoveTrack { .. } => "cmd.remove_track",
            Self::RenameTrack { .. } => "cmd.rename_track",
            Self::SetTrackMix { .. } => "cmd.set_track_mix",
            Self::InsertNote { .. } => "cmd.insert_note",
            Self::RemoveNote { .. } => "cmd.remove_note",
            Self::ReplaceNote { .. } => "cmd.edit_note",
            Self::TransposePart { .. } => "cmd.transpose_part",
            Self::SetTempo { .. } => "cmd.set_tempo",
            Self::RemoveTempo { .. } => "cmd.remove_tempo",
            Self::SetMeter { .. } => "cmd.set_meter",
            Self::RemoveMeter { .. } => "cmd.remove_meter",
            Self::SetKey { .. } => "cmd.set_key",
            Self::RemoveKey { .. } => "cmd.remove_key",
            Self::AddContributor { .. } => "cmd.add_contributor",
            Self::RemoveContributor { .. } => "cmd.remove_contributor",
            Self::AddRights { .. } => "cmd.add_rights",
            Self::RemoveRights { .. } => "cmd.remove_rights",
            Self::UpdateRights { .. } => "cmd.update_rights",
            Self::SetPartInstrument { .. } => "cmd.change_instrument",
            Self::Batch { label, .. } => label,
            Self::RestoreSnapshot { .. } => "cmd.restore_version",
            Self::AddAsset { .. } => "cmd.add_asset",
            Self::ReplaceClips { label, .. } => label,
            Self::RemoveAsset { .. } => "cmd.remove_asset",
        }
    }

    /// Aplica el comando y devuelve su inverso. En caso de error el proyecto no cambia.
    pub fn apply(self, p: &mut Project) -> Result<Command, DomainError> {
        Ok(match self {
            Self::SetTitle { title } => {
                if title.trim().is_empty() {
                    return Err(DomainError::EmptyTitle);
                }
                Self::SetTitle {
                    title: std::mem::replace(&mut p.title, title),
                }
            }
            Self::SetDescription { description } => Self::SetDescription {
                description: std::mem::replace(&mut p.description, description),
            },
            Self::AddTrack { index, track } => {
                if index > p.tracks.len() {
                    return Err(DomainError::IndexOutOfRange(index));
                }
                if p.tracks.iter().any(|t| t.id == track.id) {
                    return Err(DomainError::DuplicateTrack(track.id));
                }
                if let Some(part) = &track.part {
                    for n in &part.notes {
                        n.validate()?;
                    }
                }
                let id = track.id;
                p.tracks.insert(index, *track);
                Self::RemoveTrack { id }
            }
            Self::RemoveTrack { id } => {
                let index = p.track_index(id)?;
                let track = Box::new(p.tracks.remove(index));
                Self::AddTrack { index, track }
            }
            Self::RenameTrack { id, name } => {
                let t = p.track_mut(id)?;
                Self::RenameTrack {
                    id,
                    name: std::mem::replace(&mut t.name, name),
                }
            }
            Self::SetTrackMix { id, mix } => {
                if !(-96.0..=12.0).contains(&mix.volume_db) {
                    return Err(DomainError::InvalidVolume(mix.volume_db));
                }
                if !(-1.0..=1.0).contains(&mix.pan) {
                    return Err(DomainError::InvalidPan(mix.pan));
                }
                let t = p.track_mut(id)?;
                let old = TrackMix {
                    volume_db: t.volume_db,
                    pan: t.pan,
                    mute: t.mute,
                    solo: t.solo,
                };
                t.volume_db = mix.volume_db;
                t.pan = mix.pan;
                t.mute = mix.mute;
                t.solo = mix.solo;
                Self::SetTrackMix { id, mix: old }
            }
            Self::InsertNote { track, note } => {
                note.validate()?;
                let part = p.track_mut(track)?.part_mut()?;
                let note_id = note.id;
                part.insert_note(note);
                Self::RemoveNote { track, note_id }
            }
            Self::RemoveNote { track, note_id } => {
                let part = p.track_mut(track)?.part_mut()?;
                let i = part.note_index(note_id)?;
                Self::InsertNote {
                    track,
                    note: part.notes.remove(i),
                }
            }
            Self::ReplaceNote { track, note } => {
                note.validate()?;
                let part = p.track_mut(track)?.part_mut()?;
                let i = part.note_index(note.id)?;
                let old = part.notes.remove(i);
                part.insert_note(note);
                Self::ReplaceNote { track, note: old }
            }
            Self::TransposePart { track, interval } => {
                let part = p.track_mut(track)?.part_mut()?;
                // Calcular todo antes de modificar: o se transpone todo o nada.
                let new_pitches = part
                    .notes
                    .iter()
                    .map(|n| n.pitch.transpose(interval))
                    .collect::<Result<Vec<_>, _>>()?;
                for (n, pitch) in part.notes.iter_mut().zip(new_pitches) {
                    n.pitch = pitch;
                }
                Self::TransposePart {
                    track,
                    interval: interval.inverse(),
                }
            }
            Self::SetTempo { at, bpm } => match p.tempo.set(at, bpm)? {
                Some(old) => Self::SetTempo { at, bpm: old },
                None => Self::RemoveTempo { at },
            },
            Self::RemoveTempo { at } => Self::SetTempo {
                at,
                bpm: p.tempo.remove(at)?,
            },
            Self::SetMeter { bar, signature } => {
                TimeSignature::new(signature.numerator, signature.denominator)?;
                match p.meter.set(bar, signature) {
                    Some(old) => Self::SetMeter {
                        bar,
                        signature: old,
                    },
                    None => Self::RemoveMeter { bar },
                }
            }
            Self::RemoveMeter { bar } => {
                let signature = p
                    .meter
                    .remove(bar)
                    .ok_or(DomainError::InvalidTimeSignature(0, 0))?;
                Self::SetMeter { bar, signature }
            }
            Self::SetKey { change } => {
                crate::pitch::KeySignature::new(change.key.fifths, change.key.mode)?;
                let at = change.at;
                match p.keys.set(change) {
                    Some(old) => Self::SetKey { change: old },
                    None => Self::RemoveKey { at },
                }
            }
            Self::RemoveKey { at } => {
                let change = p
                    .keys
                    .remove(at)
                    .ok_or(DomainError::InvalidKeySignature(0))?;
                Self::SetKey { change }
            }
            Self::AddContributor { contributor } => {
                let id = contributor.id;
                p.contributors.push(contributor);
                Self::RemoveContributor { id }
            }
            Self::RemoveContributor { id } => {
                let i = p
                    .contributors
                    .iter()
                    .position(|c| c.id == id)
                    .ok_or(DomainError::IndexOutOfRange(0))?;
                Self::AddContributor {
                    contributor: p.contributors.remove(i),
                }
            }
            Self::AddRights { record } => {
                let id = record.id;
                p.rights.push(record);
                Self::RemoveRights { id }
            }
            Self::RemoveRights { id } => {
                let i = p
                    .rights
                    .iter()
                    .position(|r| r.id == id)
                    .ok_or(DomainError::IndexOutOfRange(0))?;
                Self::AddRights {
                    record: p.rights.remove(i),
                }
            }
            Self::SetPartInstrument {
                track,
                instrument_id,
                transposition,
                staves,
            } => {
                if staves.is_empty() {
                    return Err(DomainError::IndexOutOfRange(0));
                }
                // Las notas conservan su índice de pentagrama (así deshacer es exacto);
                // el grabado coloca en el último pentagrama las que no tengan el suyo.
                let part = p.track_mut(track)?.part_mut()?;
                Self::SetPartInstrument {
                    track,
                    instrument_id: std::mem::replace(&mut part.instrument_id, instrument_id),
                    transposition: std::mem::replace(&mut part.transposition, transposition),
                    staves: std::mem::replace(&mut part.staves, staves),
                }
            }
            Self::UpdateRights { record } => {
                let slot = p
                    .rights
                    .iter_mut()
                    .find(|r| r.id == record.id)
                    .ok_or(DomainError::RightsNotFound(record.id))?;
                Self::UpdateRights {
                    record: std::mem::replace(slot, record),
                }
            }
            Self::Batch { label, commands } => {
                let mut inverses: Vec<Command> = Vec::with_capacity(commands.len());
                for cmd in commands {
                    match cmd.apply(p) {
                        Ok(inv) => inverses.push(inv),
                        Err(e) => {
                            // Revertir lo aplicado, en orden inverso.
                            for inv in inverses.into_iter().rev() {
                                inv.apply(p)
                                    .expect("inverse of an applied command must apply");
                            }
                            return Err(e);
                        }
                    }
                }
                inverses.reverse();
                Self::Batch {
                    label,
                    commands: inverses,
                }
            }
            Self::RestoreSnapshot { project } => {
                let mut incoming = *project;
                if incoming.title.trim().is_empty() {
                    return Err(DomainError::EmptyTitle);
                }
                incoming.id = p.id;
                incoming.created_ms = p.created_ms;
                incoming.modified_ms = p.modified_ms;
                Self::RestoreSnapshot {
                    project: Box::new(std::mem::replace(p, incoming)),
                }
            }
            Self::ReplaceClips {
                label,
                track,
                remove,
                add,
            } => {
                for c in &add {
                    if c.length_frames == 0 {
                        return Err(DomainError::ZeroDuration);
                    }
                    if !p.assets.iter().any(|a| a.id == c.asset_id) {
                        return Err(DomainError::AssetNotFound(c.asset_id));
                    }
                }
                let t = p.track_mut(track)?;
                for id in &remove {
                    if !t.clips.iter().any(|c| c.id == *id) {
                        return Err(DomainError::ClipNotFound(*id));
                    }
                }
                for c in &add {
                    let kept_elsewhere =
                        t.clips.iter().any(|x| x.id == c.id) && !remove.contains(&c.id);
                    if kept_elsewhere || add.iter().filter(|x| x.id == c.id).count() > 1 {
                        return Err(DomainError::DuplicateClip(c.id));
                    }
                }
                let mut removed = Vec::with_capacity(remove.len());
                t.clips.retain(|c| {
                    if remove.contains(&c.id) {
                        removed.push(c.clone());
                        false
                    } else {
                        true
                    }
                });
                let added_ids = add.iter().map(|c| c.id).collect();
                t.clips.extend(add);
                t.clips.sort_by_key(|c| (c.start_frame, c.id));
                Self::ReplaceClips {
                    label,
                    track,
                    remove: added_ids,
                    add: removed,
                }
            }
            Self::AddAsset { asset } => {
                if p.assets.iter().any(|a| a.id == asset.id) {
                    return Err(DomainError::DuplicateAsset(asset.id));
                }
                let id = asset.id;
                p.assets.push(asset);
                Self::RemoveAsset { id }
            }
            Self::RemoveAsset { id } => {
                let in_use = p
                    .tracks
                    .iter()
                    .flat_map(|t| &t.clips)
                    .any(|c| c.asset_id == id);
                if in_use {
                    return Err(DomainError::AssetInUse(id));
                }
                let i = p
                    .assets
                    .iter()
                    .position(|a| a.id == id)
                    .ok_or(DomainError::AssetNotFound(id))?;
                Self::AddAsset {
                    asset: p.assets.remove(i),
                }
            }
        })
    }
}

struct Entry {
    command: Command,
    /// Identificador del estado que se alcanza al aplicar `command`.
    state: u64,
}

/// Historial de deshacer/rehacer con detección de cambios sin guardar.
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    current: u64,
    next_id: u64,
    saved: Option<u64>,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    pub fn new() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            current: 0,
            next_id: 1,
            saved: Some(0),
        }
    }

    /// Ejecuta un comando y lo registra para deshacer.
    pub fn execute(&mut self, project: &mut Project, command: Command) -> Result<(), DomainError> {
        let inverse = command.apply(project)?;
        let before = self.current;
        self.current = self.next_id;
        self.next_id += 1;
        self.undo.push(Entry {
            command: inverse,
            state: before,
        });
        self.redo.clear();
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, project: &mut Project) -> Result<bool, DomainError> {
        let Some(entry) = self.undo.pop() else {
            return Ok(false);
        };
        match entry.command.apply(project) {
            Ok(redo_cmd) => {
                self.redo.push(Entry {
                    command: redo_cmd,
                    state: self.current,
                });
                self.current = entry.state;
                Ok(true)
            }
            Err(e) => Err(e),
        }
    }

    pub fn redo(&mut self, project: &mut Project) -> Result<bool, DomainError> {
        let Some(entry) = self.redo.pop() else {
            return Ok(false);
        };
        let undo_cmd = entry.command.apply(project)?;
        self.undo.push(Entry {
            command: undo_cmd,
            state: self.current,
        });
        self.current = entry.state;
        Ok(true)
    }

    /// Identificador del estado actual (cambia con cada ejecutar/deshacer/rehacer).
    pub fn state_id(&self) -> u64 {
        self.current
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.current);
    }

    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.current)
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.command.label_key())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clef, Part, Staff};
    use crate::pitch::{SpelledPitch, Step};
    use proptest::prelude::*;

    fn project_with_track() -> (Project, Uuid) {
        let mut p = Project::new("Prueba", 0).unwrap();
        let part = Part::new(
            "andean.quena",
            vec![Staff {
                clef: Clef::TREBLE,
                lines: 5,
            }],
        );
        let t = Track::new_instrument("Quena", part);
        let id = t.id;
        p.tracks.push(t);
        (p, id)
    }

    fn note(start: u64, step: Step, alter: i8, octave: i8) -> NoteEvent {
        NoteEvent::new(
            Tick(start),
            Tick(480),
            SpelledPitch::new(step, alter, octave).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn undo_redo_restores_exact_state() {
        let (mut p, track) = project_with_track();
        let original = p.clone();
        let mut h = History::new();
        assert!(!h.is_dirty());
        h.execute(
            &mut p,
            Command::InsertNote {
                track,
                note: note(0, Step::G, 0, 4),
            },
        )
        .unwrap();
        h.execute(
            &mut p,
            Command::InsertNote {
                track,
                note: note(480, Step::A, 0, 4),
            },
        )
        .unwrap();
        h.execute(
            &mut p,
            Command::TransposePart {
                track,
                interval: Interval::MAJOR_SECOND,
            },
        )
        .unwrap();
        h.execute(
            &mut p,
            Command::SetTempo {
                at: Tick(1920),
                bpm: 90.0,
            },
        )
        .unwrap();
        let edited = p.clone();
        assert!(h.is_dirty());
        assert_eq!(
            p.tracks[0].part.as_ref().unwrap().notes[0]
                .pitch
                .to_string(),
            "A4"
        );

        while h.undo(&mut p).unwrap() {}
        assert_eq!(p, original);
        assert!(!h.is_dirty());
        while h.redo(&mut p).unwrap() {}
        assert_eq!(p, edited);
    }

    #[test]
    fn dirty_tracking_after_save_and_branch() {
        let (mut p, _) = project_with_track();
        let mut h = History::new();
        h.execute(&mut p, Command::SetTitle { title: "A".into() })
            .unwrap();
        h.mark_saved();
        assert!(!h.is_dirty());
        h.undo(&mut p).unwrap();
        assert!(h.is_dirty());
        h.execute(&mut p, Command::SetTitle { title: "B".into() })
            .unwrap();
        assert!(
            h.is_dirty(),
            "el estado guardado quedó en una rama descartada"
        );
    }

    #[test]
    fn failing_batch_leaves_project_untouched() {
        let (mut p, track) = project_with_track();
        let before = p.clone();
        let result = Command::Batch {
            label: "cmd.test".into(),
            commands: vec![
                Command::SetTitle {
                    title: "Nuevo".into(),
                },
                Command::InsertNote {
                    track,
                    note: note(0, Step::C, 0, 5),
                },
                Command::RemoveTrack { id: Uuid::new_v4() }, // falla
            ],
        }
        .apply(&mut p);
        assert!(result.is_err());
        assert_eq!(p, before);
    }

    #[test]
    fn transpose_is_all_or_nothing() {
        let (mut p, track) = project_with_track();
        let mut h = History::new();
        h.execute(
            &mut p,
            Command::InsertNote {
                track,
                note: note(0, Step::C, 0, 4),
            },
        )
        .unwrap();
        h.execute(
            &mut p,
            Command::InsertNote {
                track,
                note: note(480, Step::G, 0, 9),
            },
        )
        .unwrap();
        let before = p.clone();
        // Subir una cuarta saca Sol9 del rango MIDI: no debe cambiar nada.
        assert!(
            h.execute(
                &mut p,
                Command::TransposePart {
                    track,
                    interval: Interval::PERFECT_FOURTH
                }
            )
            .is_err()
        );
        assert_eq!(p, before);
    }

    #[test]
    fn notes_stay_sorted() {
        let (mut p, track) = project_with_track();
        let mut h = History::new();
        for start in [960, 0, 480] {
            h.execute(
                &mut p,
                Command::InsertNote {
                    track,
                    note: note(start, Step::E, 0, 4),
                },
            )
            .unwrap();
        }
        let starts: Vec<u64> = p.tracks[0]
            .part
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .map(|n| n.start.0)
            .collect();
        assert_eq!(starts, vec![0, 480, 960]);
    }

    #[test]
    fn restore_snapshot_is_undoable() {
        let (mut p, track) = project_with_track();
        let mut h = History::new();
        h.execute(
            &mut p,
            Command::InsertNote {
                track,
                note: note(0, Step::C, 0, 5),
            },
        )
        .unwrap();
        let snapshot = p.clone();
        h.execute(
            &mut p,
            Command::SetTitle {
                title: "Otra".into(),
            },
        )
        .unwrap();
        h.execute(&mut p, Command::RemoveTrack { id: track })
            .unwrap();
        let before_restore = p.clone();
        h.execute(
            &mut p,
            Command::RestoreSnapshot {
                project: Box::new(snapshot.clone()),
            },
        )
        .unwrap();
        assert_eq!(p, snapshot);
        h.undo(&mut p).unwrap();
        assert_eq!(p, before_restore);
    }

    #[test]
    fn update_rights_roundtrip() {
        use crate::rights::{RightsLayer, RightsStatus, RightsSubject};
        let (mut p, _) = project_with_track();
        let record = RightsRecord {
            id: Uuid::new_v4(),
            subject: RightsSubject::Project,
            layer: RightsLayer::Recording,
            status: RightsStatus::Unknown,
            attribution: None,
            source: None,
            notes: None,
            locked: false,
        };
        let mut h = History::new();
        h.execute(
            &mut p,
            Command::AddRights {
                record: record.clone(),
            },
        )
        .unwrap();
        let mut changed = record.clone();
        changed.status = RightsStatus::Original;
        h.execute(
            &mut p,
            Command::UpdateRights {
                record: changed.clone(),
            },
        )
        .unwrap();
        assert_eq!(p.rights, vec![changed]);
        h.undo(&mut p).unwrap();
        assert_eq!(p.rights, vec![record]);
        let missing = RightsRecord {
            id: Uuid::new_v4(),
            ..p.rights[0].clone()
        };
        assert!(
            Command::UpdateRights { record: missing }
                .apply(&mut p)
                .is_err()
        );
    }

    fn project_with_audio_clip() -> (Project, Uuid, Clip) {
        let mut p = Project::new("Audio", 0).unwrap();
        let asset = AssetRef {
            id: Uuid::new_v4(),
            sha256: "ab".repeat(32),
            original_name: "a.wav".into(),
            relative_path: "media/a.wav".into(),
            byte_len: 10,
            format: "wav".into(),
            sample_rate: Some(48_000),
            channels: Some(2),
            frames: Some(96_000),
        };
        let clip = Clip {
            id: Uuid::new_v4(),
            asset_id: asset.id,
            start_frame: 0,
            source_offset_frame: 0,
            length_frames: 96_000,
            gain_db: 0.0,
        };
        let mut t = Track::new_audio("Audio");
        t.clips.push(clip.clone());
        let id = t.id;
        p.assets.push(asset);
        p.tracks.push(t);
        (p, id, clip)
    }

    #[test]
    fn split_and_move_clips_are_undoable() {
        let (mut p, track, clip) = project_with_audio_clip();
        let original = p.clone();
        let mut h = History::new();
        // Dividir en 1 s.
        let left = Clip {
            id: Uuid::new_v4(),
            length_frames: 48_000,
            ..clip.clone()
        };
        let right = Clip {
            id: Uuid::new_v4(),
            start_frame: 48_000,
            source_offset_frame: 48_000,
            length_frames: 48_000,
            ..clip.clone()
        };
        h.execute(
            &mut p,
            Command::ReplaceClips {
                label: "cmd.split_clip".into(),
                track,
                remove: vec![clip.id],
                add: vec![right.clone(), left.clone()],
            },
        )
        .unwrap();
        let clips = &p.tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(
            clips[0].id, left.id,
            "los clips quedan ordenados por inicio"
        );
        // Mover la mitad derecha a 3 s.
        let moved = Clip {
            start_frame: 144_000,
            ..right.clone()
        };
        h.execute(
            &mut p,
            Command::ReplaceClips {
                label: "cmd.move_clip".into(),
                track,
                remove: vec![right.id],
                add: vec![moved],
            },
        )
        .unwrap();
        assert_eq!(p.tracks[0].clips[1].start_frame, 144_000);
        assert_eq!(h.undo_label(), Some("cmd.move_clip"));
        while h.undo(&mut p).unwrap() {}
        assert_eq!(p, original);
    }

    #[test]
    fn replace_clips_validates() {
        let (mut p, track, clip) = project_with_audio_clip();
        let before = p.clone();
        let zero = Clip {
            id: Uuid::new_v4(),
            length_frames: 0,
            ..clip.clone()
        };
        assert!(
            Command::ReplaceClips {
                label: "x".into(),
                track,
                remove: vec![],
                add: vec![zero]
            }
            .apply(&mut p)
            .is_err()
        );
        let foreign = Clip {
            id: Uuid::new_v4(),
            asset_id: Uuid::new_v4(),
            ..clip.clone()
        };
        assert!(
            Command::ReplaceClips {
                label: "x".into(),
                track,
                remove: vec![],
                add: vec![foreign]
            }
            .apply(&mut p)
            .is_err()
        );
        assert!(
            Command::ReplaceClips {
                label: "x".into(),
                track,
                remove: vec![Uuid::new_v4()],
                add: vec![]
            }
            .apply(&mut p)
            .is_err()
        );
        let dup = clip.clone();
        assert!(
            Command::ReplaceClips {
                label: "x".into(),
                track,
                remove: vec![],
                add: vec![dup]
            }
            .apply(&mut p)
            .is_err()
        );
        assert_eq!(p, before);
    }

    #[test]
    fn change_instrument_roundtrip() {
        let (mut p, track) = project_with_track();
        let mut h = History::new();
        // Una nota en el pentagrama 1 (como en un piano) debe sobrevivir a ida y vuelta.
        let mut n = note(0, Step::C, 0, 3);
        n.staff = 1;
        h.execute(&mut p, Command::InsertNote { track, note: n })
            .unwrap();
        let before = p.clone();
        let clar = crate::instruments::instrument("woodwinds.clarinet_bb")
            .unwrap()
            .new_part();
        h.execute(
            &mut p,
            Command::SetPartInstrument {
                track,
                instrument_id: clar.instrument_id.clone(),
                transposition: clar.transposition,
                staves: clar.staves.clone(),
            },
        )
        .unwrap();
        assert_eq!(
            p.tracks[0].part.as_ref().unwrap().instrument_id,
            "woodwinds.clarinet_bb"
        );
        h.undo(&mut p).unwrap();
        assert_eq!(p, before);
    }

    #[test]
    fn command_serializes() {
        let cmd = Command::SetTempo {
            at: Tick(0),
            bpm: 96.0,
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(json, r#"{"type":"set_tempo","at":0,"bpm":96.0}"#);
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), cmd);
    }

    proptest! {
        #[test]
        fn random_edit_sequences_undo_to_original(ops in prop::collection::vec((0u8..4, 0u64..20, 0usize..7), 1..40)) {
            let (mut p, track) = project_with_track();
            let original = p.clone();
            let mut h = History::new();
            for (op, pos, step) in ops {
                let steps = [Step::C, Step::D, Step::E, Step::F, Step::G, Step::A, Step::B];
                let cmd = match op {
                    0 => Command::InsertNote { track, note: note(pos * 240, steps[step], 0, 4) },
                    1 => Command::SetTempo { at: Tick(pos * 960), bpm: 60.0 + pos as f64 },
                    2 => Command::TransposePart { track, interval: Interval::new(step as i8 - 3, [ -5, -3, -2, 0, 2, 4, 5][step]) },
                    _ => {
                        let notes = &p.tracks[0].part.as_ref().unwrap().notes;
                        match notes.get(pos as usize % notes.len().max(1)) {
                            Some(n) => Command::RemoveNote { track, note_id: n.id },
                            None => continue,
                        }
                    }
                };
                let _ = h.execute(&mut p, cmd);
            }
            while h.undo(&mut p).unwrap() {}
            prop_assert_eq!(p, original);
        }
    }
}
