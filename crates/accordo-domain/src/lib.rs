//! Modelo de dominio musical de ACCORDO.
//!
//! Este crate no realiza E/S: no conoce SQLite, dispositivos de audio ni
//! servicios de IA. Todo cambio al proyecto pasa por [`command::Command`],
//! que devuelve su comando inverso para deshacer/rehacer.

pub mod command;
pub mod error;
pub mod instruments;
pub mod model;
pub mod pitch;
pub mod rights;
pub mod time;

pub use command::{Command, History, TrackMix};
pub use error::DomainError;
pub use model::{
    Articulation, AssetRef, Clef, ClefSign, Clip, Dynamic, NoteEvent, NoteStatus, Part, Project,
    Staff, Track, TrackKind,
};
pub use pitch::{Interval, KeySignature, Mode, SpelledPitch, Step};
pub use rights::{
    Contributor, ExportDecision, ExportPurpose, RightsLayer, RightsRecord, RightsStatus,
    RightsSubject, Role, evaluate_export,
};
pub use time::{
    KeyChange, KeyMap, MeterChange, MeterMap, PPQ, TempoChange, TempoMap, Tick, TimeSignature,
};

/// Versión del formato de proyecto que produce este código.
pub const FORMAT_VERSION: u32 = 1;
