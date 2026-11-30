//! Ritmos: plantillas de acompañamiento (bajo, acorde y percusión), cambio de
//! ritmo de una canción y mezcla de ritmos por secciones y por capas.
//!
//! Es un motor de reglas, no un modelo de IA: los patrones vienen de
//! plantillas que el usuario crea, edita o aprende de grabaciones de
//! referencia ([`learn`]). ACCORDO no trae patrones de géneros inventados.

pub mod arrange;
pub mod autolearn;
pub mod beats;
mod convert;
pub mod drafts;
pub mod genres;
pub mod identify;
pub mod learn;
pub mod melodic;
mod pattern;

pub use convert::{Conversion, ConvertOptions, Quantize, Section, convert, is_compound};
pub use pattern::{BassDegree, BassHit, ChordHit, DrumHit, RhythmPattern};

#[derive(Debug, thiserror::Error)]
pub enum StyleError {
    #[error("invalid pattern: {0}")]
    InvalidPattern(String),
    #[error("pattern {0} not found")]
    PatternNotFound(uuid::Uuid),
    #[error("invalid section: {0}")]
    InvalidSection(String),
    #[error("{0}")]
    Domain(#[from] accordo_domain::DomainError),
}

impl StyleError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPattern(_) => "style.invalid_pattern",
            Self::PatternNotFound(_) => "style.pattern_not_found",
            Self::InvalidSection(_) => "style.invalid_section",
            Self::Domain(_) => "style.domain",
        }
    }
}
