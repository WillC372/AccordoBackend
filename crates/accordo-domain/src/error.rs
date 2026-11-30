use thiserror::Error;

/// Errores de validación del dominio musical.
///
/// Los mensajes son técnicos (en inglés); la interfaz los traduce a partir
/// de [`DomainError::code`].
#[derive(Debug, Clone, PartialEq, Error)]
pub enum DomainError {
    #[error("tempo must be a finite value between 1 and 1000 BPM, got {0}")]
    InvalidTempo(f64),
    #[error("the tempo change at tick 0 cannot be removed")]
    CannotRemoveInitialTempo,
    #[error("no tempo change exists at tick {0}")]
    TempoChangeNotFound(u64),
    #[error("invalid time signature {0}/{1}")]
    InvalidTimeSignature(u8, u8),
    #[error("invalid key signature with {0} fifths")]
    InvalidKeySignature(i8),
    #[error("pitch out of MIDI range (0-127): {0}")]
    PitchOutOfRange(i32),
    #[error("invalid alteration {0}; supported range is -3..=3")]
    InvalidAlteration(i8),
    #[error("track {0} not found")]
    TrackNotFound(uuid::Uuid),
    #[error("note {0} not found")]
    NoteNotFound(uuid::Uuid),
    #[error("track {0} has no musical part")]
    TrackHasNoPart(uuid::Uuid),
    #[error("a track with id {0} already exists")]
    DuplicateTrack(uuid::Uuid),
    #[error("note duration must be greater than zero")]
    ZeroDuration,
    #[error("volume must be between -96 and +12 dB, got {0}")]
    InvalidVolume(f32),
    #[error("pan must be between -1 and 1, got {0}")]
    InvalidPan(f32),
    #[error("velocity must be between 1 and 127, got {0}")]
    InvalidVelocity(u8),
    #[error("index {0} out of range")]
    IndexOutOfRange(usize),
    #[error("title must not be empty")]
    EmptyTitle,
    #[error("asset {0} already exists")]
    DuplicateAsset(uuid::Uuid),
    #[error("asset {0} not found")]
    AssetNotFound(uuid::Uuid),
    #[error("asset {0} is used by a clip")]
    AssetInUse(uuid::Uuid),
    #[error("rights record {0} not found")]
    RightsNotFound(uuid::Uuid),
    #[error("clip {0} not found")]
    ClipNotFound(uuid::Uuid),
    #[error("clip {0} already exists")]
    DuplicateClip(uuid::Uuid),
    #[error("the owner of a registered work cannot be changed or removed")]
    OwnerLocked,
    #[error("an arranger can only be credited when there is an arrangement")]
    ArrangerWithoutArrangement,
}

impl DomainError {
    /// Código estable para traducir el error en la interfaz.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidTempo(_) => "domain.invalid_tempo",
            Self::OwnerLocked => "rights.owner_locked",
            Self::ArrangerWithoutArrangement => "rights.arranger_without_arrangement",
            Self::CannotRemoveInitialTempo => "domain.cannot_remove_initial_tempo",
            Self::TempoChangeNotFound(_) => "domain.tempo_change_not_found",
            Self::InvalidTimeSignature(..) => "domain.invalid_time_signature",
            Self::InvalidKeySignature(_) => "domain.invalid_key_signature",
            Self::PitchOutOfRange(_) => "domain.pitch_out_of_range",
            Self::InvalidAlteration(_) => "domain.invalid_alteration",
            Self::TrackNotFound(_) => "domain.track_not_found",
            Self::NoteNotFound(_) => "domain.note_not_found",
            Self::TrackHasNoPart(_) => "domain.track_has_no_part",
            Self::DuplicateTrack(_) => "domain.duplicate_track",
            Self::ZeroDuration => "domain.zero_duration",
            Self::InvalidVolume(_) => "domain.invalid_volume",
            Self::InvalidPan(_) => "domain.invalid_pan",
            Self::InvalidVelocity(_) => "domain.invalid_velocity",
            Self::IndexOutOfRange(_) => "domain.index_out_of_range",
            Self::EmptyTitle => "domain.empty_title",
            Self::DuplicateAsset(_) => "domain.duplicate_asset",
            Self::AssetNotFound(_) => "domain.asset_not_found",
            Self::AssetInUse(_) => "domain.asset_in_use",
            Self::RightsNotFound(_) => "domain.rights_not_found",
            Self::ClipNotFound(_) => "domain.clip_not_found",
            Self::DuplicateClip(_) => "domain.duplicate_clip",
        }
    }
}
