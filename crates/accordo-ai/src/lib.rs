//! Modelos de IA locales de ACCORDO. Todo se ejecuta en la CPU del equipo,
//! sin red, con [tract](https://github.com/sonos/tract) (MIT/Apache-2.0).

pub mod separate;
pub mod transcribe;

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("model error: {0}")]
    Model(String),
    #[error("audio error: {0}")]
    Audio(#[from] accordo_audio::AudioError),
    #[error("cancelled")]
    Cancelled,
}

impl From<tract_onnx::prelude::TractError> for AiError {
    fn from(e: tract_onnx::prelude::TractError) -> Self {
        AiError::Model(e.to_string())
    }
}
