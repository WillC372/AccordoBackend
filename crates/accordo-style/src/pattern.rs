//! Plantilla de ritmo: uno a cuatro compases de un compás dado, con golpes de
//! bajo (por grado del acorde), de acorde (rasgueo o golpe) y de percusión
//! (sonidos de percusión General MIDI). Posiciones en tics desde el inicio de
//! la plantilla (960 por negra).

use accordo_domain::TimeSignature;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::StyleError;

/// Nota del bajo respecto al acorde vigente.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BassDegree {
    Root,
    Third,
    Fifth,
    Octave,
    /// Quinta por debajo de la raíz.
    LowFifth,
}

impl BassDegree {
    /// Semitonos desde la raíz según la calidad del acorde.
    pub fn semitones(self, minor: bool, diminished: bool) -> i32 {
        match self {
            Self::Root => 0,
            Self::Third => {
                if minor || diminished {
                    3
                } else {
                    4
                }
            }
            Self::Fifth => {
                if diminished {
                    6
                } else {
                    7
                }
            }
            Self::Octave => 12,
            Self::LowFifth => {
                if diminished {
                    -6
                } else {
                    -5
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BassHit {
    pub at: u32,
    pub dur: u32,
    pub degree: BassDegree,
    pub velocity: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChordHit {
    pub at: u32,
    pub dur: u32,
    pub velocity: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrumHit {
    pub at: u32,
    pub dur: u32,
    /// Sonido de percusión General MIDI (35 bombo … 81 triángulo).
    pub key: u8,
    pub velocity: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RhythmPattern {
    pub id: Uuid,
    pub name: String,
    /// Género o ritmo («Bambuco sureño», «Cumbia»…).
    pub genre: String,
    /// Ritmo del catálogo al que corresponde (ver [`crate::genres`]).
    #[serde(default)]
    pub genre_id: Option<String>,
    pub meter: TimeSignature,
    /// Compases que dura la plantilla (1..=4); se repite.
    pub bars: u8,
    pub bass: Vec<BassHit>,
    pub harmony: Vec<ChordHit>,
    pub percussion: Vec<DrumHit>,
    /// De dónde se aprendió (nombre de la grabación de referencia).
    pub source: Option<String>,
    /// `true` cuando un músico la revisó y la dio por buena.
    pub validated: bool,
    #[serde(default)]
    pub notes: String,
}

impl RhythmPattern {
    pub fn new(name: &str, genre: &str, meter: TimeSignature, bars: u8) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            genre: genre.to_owned(),
            genre_id: crate::genres::GENRES
                .iter()
                .find(|g| g.name.eq_ignore_ascii_case(genre) || g.id == genre)
                .map(|g| g.id.to_owned()),
            meter,
            bars,
            bass: Vec::new(),
            harmony: Vec::new(),
            percussion: Vec::new(),
            source: None,
            validated: false,
            notes: String::new(),
        }
    }

    /// Si el ritmo asociado ya no está en el catálogo (se quitó), la
    /// plantilla se conserva sin ritmo asociado en lugar de perderse.
    pub fn forget_unknown_genre(&mut self) {
        if self
            .genre_id
            .as_deref()
            .is_some_and(|id| crate::genres::genre(id).is_none())
        {
            self.genre_id = None;
        }
    }

    pub fn bar_ticks(&self) -> u64 {
        self.meter.bar_ticks()
    }

    pub fn len_ticks(&self) -> u64 {
        self.bar_ticks() * self.bars as u64
    }

    pub fn validate(&self) -> Result<(), StyleError> {
        let bad = |m: String| Err(StyleError::InvalidPattern(m));
        if self.name.trim().is_empty() || self.name.len() > 80 {
            return bad("name must have 1..=80 characters".into());
        }
        if let Some(id) = &self.genre_id {
            if crate::genres::genre(id).is_none() {
                return bad(format!("unknown rhythm {id}"));
            }
        }
        if !(1..=4).contains(&self.bars) {
            return bad("bars must be 1..=4".into());
        }
        TimeSignature::new(self.meter.numerator, self.meter.denominator)?;
        let len = self.len_ticks();
        let spans = self
            .bass
            .iter()
            .map(|h| (h.at, h.dur, h.velocity))
            .chain(self.harmony.iter().map(|h| (h.at, h.dur, h.velocity)))
            .chain(self.percussion.iter().map(|h| (h.at, h.dur, h.velocity)));
        for (at, dur, vel) in spans {
            if at as u64 >= len || dur == 0 || vel == 0 || vel > 127 {
                return bad(format!(
                    "hit at {at} (dur {dur}, velocity {vel}) is out of range"
                ));
            }
        }
        if self.percussion.iter().any(|h| !(27..=87).contains(&h.key)) {
            return bad("percussion keys must be General MIDI drum sounds (27..=87)".into());
        }
        let total = self.bass.len() + self.harmony.len() + self.percussion.len();
        if total > 512 {
            return bad("too many hits".into());
        }
        Ok(())
    }
}
